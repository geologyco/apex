//! A calculator in the search bar: sums, percentages, units and number bases,
//! worked out as they are typed. Enter copies the result.
//!
//! Its row goes above all but an exact alias, so it only speaks up for what
//! can be nothing but a sum: `7-zip` and `office 365` are not.

use std::sync::Arc;

use crate::fuzzy::Query;
use crate::plugin::{ALIAS_BOOST, Action, ActionResult, Icon, Plugin, ResultItem, Stock};

pub const ID: &str = "calculator";

/// Longer than any sum someone types. What is in brackets is worked out by
/// recursion, so this also keeps a pasted `((((` from using up the stack.
const MAX_LENGTH: usize = 200;

/// The units of each kind: what each goes by, the first being how it is
/// shown, and how much it is in the base unit.
const UNITS: [&[(&str, f64)]; 10] = [
    // length
    &[
        ("m metre metres meter meters", 1.0),
        ("km kilometre kilometres kilometer kilometers", 1000.0),
        ("cm centimetre centimetres centimeter centimeters", 0.01),
        ("mm millimetre millimetres millimeter millimeters", 0.001),
        ("mi mile miles", 1609.344),
        ("nmi", 1852.0),
        ("yd yard yards", 0.9144),
        ("ft foot feet", 0.3048),
        ("in inch inches", 0.0254),
    ],
    // mass
    &[
        ("g gram grams", 1.0),
        ("kg kilo kilos kilogram kilograms", 1000.0),
        ("mg milligram milligrams", 0.001),
        ("t tonne tonnes", 1e6),
        ("lb lbs pound pounds", 453.59237),
        ("oz ounce ounces", 28.349523125),
        ("st stone", 6350.29318),
    ],
    // volume, in the measures of the US
    &[
        ("l litre litres liter liters", 1.0),
        ("ml millilitre millilitres milliliter milliliters", 0.001),
        ("gal gallon gallons", 3.785411784),
        ("qt quart quarts", 0.946352946),
        ("pt pint pints", 0.473176473),
        ("cup cups", 0.2365882365),
        ("tbsp", 0.01478676478125),
        ("tsp", 0.00492892159375),
    ],
    // time
    &[
        ("s sec secs second seconds", 1.0),
        ("ms millisecond milliseconds", 0.001),
        ("min mins minute minutes", 60.0),
        ("h hr hrs hour hours", 3600.0),
        ("d day days", 86400.0),
        ("wk week weeks", 604800.0),
        ("yr year years", 31557600.0),
    ],
    // data
    &[
        ("B byte bytes", 1.0),
        ("KB", 1e3),
        ("MB", 1e6),
        ("GB", 1e9),
        ("TB", 1e12),
        ("PB", 1e15),
        ("KiB", 1024.0),
        ("MiB", 1048576.0),
        ("GiB", 1073741824.0),
        ("TiB", 1099511627776.0),
        ("bit bits", 0.125),
        ("Kbit Kbits", 125.0),
        ("Mbit Mbits", 125e3),
        ("Gbit Gbits", 125e6),
    ],
    // speed
    &[
        ("m/s mps", 1.0),
        ("km/h kmh kph", 1.0 / 3.6),
        ("mph", 0.44704),
        ("kn knot knots", 1852.0 / 3600.0),
    ],
    // area
    &[
        ("m² m2 sqm", 1.0),
        ("km² km2", 1e6),
        ("cm² cm2", 1e-4),
        ("ft² ft2 sqft", 0.09290304),
        ("ha hectare hectares", 1e4),
        ("ac acre acres", 4046.8564224),
    ],
    // angle
    &[
        ("rad radian radians", 1.0),
        ("deg degree degrees °", std::f64::consts::PI / 180.0),
    ],
    // power
    &[
        ("W watt watts", 1.0),
        ("kW kilowatt kilowatts", 1000.0),
        ("hp", 745.69987158227),
    ],
    // temperature, whose units also differ in where they begin
    &[
        ("K kelvin", 1.0),
        ("°C c celsius", 1.0),
        ("°F f fahrenheit", 5.0 / 9.0),
    ],
];
const ANGLE: usize = 7;

type Function = fn(f64) -> f64;

const FUNCTIONS: [(&str, Function); 17] = [
    ("sqrt", f64::sqrt),
    ("√", f64::sqrt),
    ("cbrt", f64::cbrt),
    ("abs", f64::abs),
    ("round", f64::round),
    ("floor", f64::floor),
    ("ceil", f64::ceil),
    ("ln", f64::ln),
    ("log2", f64::log2),
    ("log", f64::log10),
    ("exp", f64::exp),
    ("sin", f64::sin),
    ("cos", f64::cos),
    ("tan", f64::tan),
    ("asin", f64::asin),
    ("acos", f64::acos),
    ("atan", f64::atan),
];

#[derive(Clone, Copy)]
struct Unit {
    /// Which of [`UNITS`] it is among.
    kind: usize,
    name: &'static str,
    size: f64,
}

impl Unit {
    /// The unit that `text` begins with, by the longest name that fits, and
    /// what comes after it.
    fn at_start(text: &str) -> Option<(Unit, &str)> {
        let mut found: Option<(Unit, &str)> = None;
        for (kind, units) in UNITS.iter().enumerate() {
            for &(names, size) in *units {
                for name in names.split(' ') {
                    let Some((start, rest)) = text.split_at_checked(name.len()) else {
                        continue;
                    };
                    let whole = !rest.starts_with(|c: char| c.is_alphanumeric());
                    let longest = found.is_none_or(|(_, r)| rest.len() < r.len());
                    if whole && longest && start.eq_ignore_ascii_case(name) {
                        let name = names.split(' ').next().unwrap_or(name);
                        found = Some((Unit { kind, name, size }, rest));
                    }
                }
            }
        }
        found
    }

    /// Where its zero is, in the base unit.
    fn zero(self) -> f64 {
        match self.name {
            "°C" => 273.15,
            "°F" => 459.67 * 5.0 / 9.0,
            _ => 0.0,
        }
    }

    /// What `n` of this unit is in another.
    fn to(self, other: Unit, n: f64) -> Option<f64> {
        let base = n * self.size + self.zero();
        (self.kind == other.kind).then(|| (base - other.zero()) / other.size)
    }
}

#[derive(Clone, Copy)]
struct Value {
    n: f64,
    unit: Option<Unit>,
    /// Whether `n` is in hundredths. Adding that to something adds that much
    /// of it, as on any pocket calculator.
    percent: bool,
}

impl Value {
    fn new(n: f64) -> Self {
        Self {
            n,
            unit: None,
            percent: false,
        }
    }

    /// Itself as a number of nothing in particular.
    fn number(self) -> Option<f64> {
        let n = if self.percent { self.n / 100.0 } else { self.n };
        self.unit.is_none().then_some(n)
    }

    fn plus(self, other: Value, sign: f64) -> Option<Value> {
        if other.percent && !self.percent {
            let n = self.n * (1.0 + sign * other.n / 100.0);
            return Some(Value { n, ..self });
        }
        let n = match (self.unit, other.unit) {
            (None, None) if self.percent == other.percent => other.n,
            (Some(a), Some(b)) if a.name == b.name => other.n,
            // Degrees that begin elsewhere do not add up.
            (Some(a), Some(b)) if a.zero() == b.zero() => b.to(a, other.n)?,
            _ => return None,
        };
        Some(Value {
            n: self.n + sign * n,
            ..self
        })
    }

    fn times(self, other: Value) -> Option<Value> {
        // At most one of them is of something.
        let (of, by) = if other.unit.is_some() {
            (other, self)
        } else {
            (self, other)
        };
        let n = if of.percent { of.n / 100.0 } else { of.n } * by.number()?;
        Some(Value {
            n,
            percent: false,
            ..of
        })
    }

    fn over(self, other: Value) -> Option<Value> {
        if let (Some(a), Some(b)) = (self.unit, other.unit) {
            // How many times one goes into the other.
            return Some(Value::new(self.n / b.to(a, other.n)?));
        }
        self.times(Value::new(1.0 / other.number()?))
    }
}

/// Works out what it reads, each method the operators of one rank.
struct Parser<'a> {
    rest: &'a str,
    /// Whether there was anything to work out.
    worked: bool,
}

impl Parser<'_> {
    fn eat(&mut self, token: &str) -> bool {
        let rest = self.rest.trim_start().strip_prefix(token);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    /// [`Self::eat`], for a word: not when it is only the start of another.
    fn word(&mut self, word: &str) -> bool {
        let before = self.rest;
        let whole = self.eat(word) && !self.rest.starts_with(char::is_alphanumeric);
        if !whole {
            self.rest = before;
        }
        whole
    }

    /// Whether a number comes next.
    fn at_number(&self) -> bool {
        let next = self.rest.trim_start();
        next.starts_with(|c: char| c.is_ascii_digit() || c == '.')
    }

    fn sum(&mut self) -> Option<Value> {
        let mut left = self.product()?;
        loop {
            left = if self.eat("+") {
                left.plus(self.product()?, 1.0)?
            } else if self.eat("-") || self.eat("−") {
                left.plus(self.product()?, -1.0)?
            } else if left.unit.is_some() && self.at_number() {
                // `5 ft 3 in`, `1 h 30 min`
                left.plus(self.product()?, 1.0)?
            } else {
                return Some(left);
            };
            self.worked = true;
        }
    }

    fn product(&mut self) -> Option<Value> {
        let mut left = self.signed()?;
        loop {
            left = if self.eat("*") || self.eat("×") || self.eat("x") || self.word("of") {
                left.times(self.signed()?)?
            } else if self.eat("/") || self.eat("÷") {
                left.over(self.signed()?)?
            } else if self.eat("%") || self.word("mod") {
                Value::new(left.number()?.rem_euclid(self.signed()?.number()?))
            } else if self.rest.trim_start().starts_with('(') {
                left.times(self.signed()?)?
            } else {
                return Some(left);
            };
            self.worked = true;
        }
    }

    fn signed(&mut self) -> Option<Value> {
        if self.eat("-") || self.eat("−") {
            let value = self.signed()?;
            return Some(Value {
                n: -value.n,
                ..value
            });
        }
        let base = self.quantity()?;
        if !self.eat("^") && !self.eat("**") {
            return Some(base);
        }
        self.worked = true;
        let power = self.signed()?.number()?;
        Some(Value::new(base.number()?.powf(power)))
    }

    /// A number, and what is written after it: its unit, `%` or `!`.
    fn quantity(&mut self) -> Option<Value> {
        let mut value = self.atom()?;
        while self.eat("!") {
            let n = value.number().filter(|n| n.fract() == 0.0)?;
            if !(0.0..=170.0).contains(&n) {
                return None;
            }
            value = Value::new((1..=n as u32).map(f64::from).product());
            self.worked = true;
        }
        let after = self.rest.trim_start();
        if let Some(rest) = after.strip_prefix('%') {
            // Between two numbers it is a remainder.
            let next = rest.trim_start();
            if !next.starts_with(|c: char| c.is_ascii_digit() || c == '(') {
                self.rest = rest;
                value.percent = true;
            }
        } else if let Some((unit, rest)) = Unit::at_start(after).filter(|_| value.unit.is_none()) {
            self.rest = rest;
            value.unit = Some(unit);
        }
        Some(value)
    }

    fn atom(&mut self) -> Option<Value> {
        if self.eat("(") {
            let value = self.sum()?;
            // The last ones may still have to be typed.
            return (self.eat(")") || self.rest.trim().is_empty()).then_some(value);
        }
        for (name, function) in FUNCTIONS {
            if self.word(name) {
                self.worked = true;
                let value = self.quantity()?;
                let n = match value.unit {
                    Some(angle) if angle.kind == ANGLE => value.n * angle.size,
                    _ => value.number()?,
                };
                return Some(Value::new(function(n)));
            }
        }
        if self.word("pi") || self.eat("π") {
            return Some(Value::new(std::f64::consts::PI));
        }
        if self.word("e") {
            return Some(Value::new(std::f64::consts::E));
        }
        self.number().map(Value::new)
    }

    fn number(&mut self) -> Option<f64> {
        let text = self.rest.trim_start();
        for (prefix, radix) in [("0x", 16), ("0b", 2), ("0o", 8)] {
            if let Some(digits) = text.strip_prefix(prefix) {
                let end = digits.find(|c: char| !c.is_digit(radix));
                let (digits, rest) = digits.split_at(end.unwrap_or(digits.len()));
                self.rest = rest;
                self.worked = true;
                return u64::from_str_radix(digits, radix).ok().map(|n| n as f64);
            }
        }
        let bytes = text.as_bytes();
        let digits = |from: usize| {
            let rest = bytes.get(from..).unwrap_or_default();
            rest.iter().take_while(|b| b.is_ascii_digit()).count()
        };
        let mut end = digits(0);
        // 1,000,000
        while end > 0 && bytes.get(end) == Some(&b',') && digits(end + 1) == 3 {
            end += 4;
        }
        if bytes.get(end) == Some(&b'.') {
            end += 1 + digits(end + 1);
        }
        // 2.5e6
        if bytes.get(end) == Some(&b'e') {
            let sign = matches!(bytes.get(end + 1), Some(b'+' | b'-'));
            let exponent = digits(end + 1 + sign as usize);
            if exponent > 0 {
                end += 1 + sign as usize + exponent;
            }
        }
        let (number, rest) = text.split_at(end);
        self.rest = rest;
        number.replace(',', "").parse().ok()
    }
}

/// What a result is to be shown as.
enum Target {
    Unit(Unit),
    Base(u32),
}

impl Target {
    fn parse(text: &str) -> Option<Self> {
        Some(match text.trim() {
            "hex" | "hexadecimal" => Self::Base(16),
            "bin" | "binary" => Self::Base(2),
            "oct" | "octal" => Self::Base(8),
            "dec" | "decimal" => Self::Base(10),
            name => {
                let (unit, rest) = Unit::at_start(name)?;
                return rest.is_empty().then_some(Self::Unit(unit));
            }
        })
    }
}

/// What `text` comes to, as it is shown and as it is copied. `None` when it
/// is no sum, or not all of it is one.
fn answer(text: &str) -> Option<(String, String)> {
    if text.len() > MAX_LENGTH {
        return None;
    }
    let text = text.trim().trim_matches('=').to_lowercase();
    // `10 in in cm`: the last one is the word, if what follows is a unit.
    let (sum, target) = [" in ", " to ", " as "]
        .into_iter()
        .filter_map(|word| {
            let at = text.rfind(word)?;
            Some((&text[..at], Target::parse(&text[at + word.len()..])?))
        })
        .max_by_key(|(sum, _)| sum.len())
        .map_or((&*text, None), |(sum, target)| (sum, Some(target)));

    let mut parser = Parser {
        rest: sum,
        worked: target.is_some(),
    };
    let mut value = parser.sum()?;
    if !parser.rest.trim().is_empty() || !parser.worked {
        return None;
    }
    match target {
        Some(Target::Unit(unit)) => {
            value.n = value.unit?.to(unit, value.n)?;
            value.unit = Some(unit);
        }
        Some(Target::Base(base)) if base != 10 => {
            let n = value.number()?;
            // Beyond this, not every whole number is one of a computer's.
            if n.fract() != 0.0 || !(0.0..9e15).contains(&n) {
                return None;
            }
            let n = n as u64;
            let shown = match base {
                16 => format!("{n:#x}"),
                8 => format!("{n:#o}"),
                _ => format!("{n:#b}"),
            };
            return Some((shown.clone(), shown));
        }
        _ => {}
    }
    if !value.n.is_finite() {
        return None;
    }
    let copied = written(value.n);
    let mut shown = grouped(&copied);
    if value.percent {
        shown.push('%');
    }
    if let Some(unit) = value.unit {
        shown.push(' ');
        shown.push_str(unit.name);
    }
    Some((shown, copied))
}

/// A number to twelve digits, past which there is only what is left over
/// from working in binary.
fn written(n: f64) -> String {
    let size = n.abs();
    if size != 0.0 && !(1e-6..1e15).contains(&size) {
        let exponent = size.log10().floor() as i32;
        return format!("{}e{exponent}", written(n / 10f64.powi(exponent)));
    }
    let whole = if size < 1.0 {
        0
    } else {
        size.log10() as usize + 1
    };
    let places = 12usize.saturating_sub(whole);
    let scale = 10u64.pow(places as u32);
    let scaled = (size * scale as f64).round() as u64;
    let sign = if n < 0.0 && scaled > 0 { "-" } else { "" };
    let mut out = format!("{sign}{}", scaled / scale);
    let part = scaled % scale;
    if part > 0 {
        out.push_str(format!(".{part:0places$}").trim_end_matches('0'));
    }
    out
}

/// A number with its thousands set apart.
fn grouped(number: &str) -> String {
    let end = number.find(['.', 'e']).unwrap_or(number.len());
    let mut out = String::with_capacity(number.len() + end / 3);
    for (i, c) in number.char_indices() {
        let left = end.saturating_sub(i);
        if i > 0 && i < end && left % 3 == 0 && !out.ends_with('-') {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub struct Calculator(Arc<Icon>);

impl Default for Calculator {
    fn default() -> Self {
        Self(Arc::new(Icon::glyph(Stock::Calculator)))
    }
}

impl Plugin for Calculator {
    fn id(&self) -> &'static str {
        ID
    }

    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        // Nearly everything typed has no digit in it.
        if !q.text.bytes().any(|b| b.is_ascii_digit()) {
            return;
        }
        if let Some((shown, copied)) = answer(q.text) {
            out.push(ResultItem {
                plugin: ID,
                title: shown.into(),
                badge: None,
                category: format!("= {}", q.text.trim().trim_matches('=')).into(),
                subtitle: "Calculator".into(),
                payload: copied.into(),
                // Above any name, below an alias that is exactly this.
                score: ALIAS_BOOST - 500,
                icon: Some(self.0.clone()),
            });
        }
    }

    fn verb(&self, _item: &ResultItem) -> &'static str {
        "Copy"
    }

    fn activate(&mut self, item: &ResultItem, _args: &[String]) -> ActionResult {
        ActionResult::Copy(item.payload.to_string())
    }

    fn actions(&self, _item: &ResultItem) -> Vec<Action> {
        vec![Action {
            id: "copy",
            label: "Copy".to_string(),
        }]
    }

    fn run_action(&mut self, _action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        self.activate(item, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        answer(text).map_or("nothing".to_string(), |a| a.0)
    }

    #[test]
    fn sums_go_by_the_usual_ranks() {
        for (sum, result) in [
            ("2+2", "4"),
            ("2 + 3 * 4", "14"),
            ("(2 + 3) * 4", "20"),
            ("2(3 + 4", "14"),
            ("-2^2", "-4"),
            ("2^3^2", "512"),
            ("2 ** 0.5", "1.41421356237"),
            ("10 / 4", "2.5"),
            ("7 x 6", "42"),
            ("7x6", "42"),
            ("8 ÷ 2 × 3", "12"),
            ("10 % 3", "1"),
            ("-7 mod 3", "2"),
            ("5!", "120"),
            ("0.1 + 0.2", "0.3"),
            ("1/3", "0.333333333333"),
            ("1 - 1", "0"),
            ("1,000,000 * 3.5", "3,500,000"),
            ("-1234.5 * 1", "-1,234.5"),
            ("2.5e6 / 1e3", "2,500"),
            ("10^20", "1e20"),
            ("1/10^9", "1e-9"),
            ("2 * pi", "6.28318530718"),
            ("sqrt(16) + abs(-3)", "7"),
            ("sin(90 deg)", "1"),
            ("log2 1024", "10"),
            ("= 6 * 7 =", "42"),
        ] {
            assert_eq!(shown(sum), result, "{sum}");
        }
    }

    #[test]
    fn a_percentage_is_of_what_it_is_added_to() {
        for (sum, result) in [
            ("15% of 80", "12"),
            ("200 + 10%", "220"),
            ("200 - 10%", "180"),
            ("20% * 50", "10"),
            ("50 / 20%", "250"),
            ("10% + 5%", "15%"),
            ("80 km + 25%", "100 km"),
        ] {
            assert_eq!(shown(sum), result, "{sum}");
        }
    }

    #[test]
    fn units_convert_within_their_kind() {
        for (sum, result) in [
            ("10 km in miles", "6.21371192237 mi"),
            ("5 ft 3 in in cm", "160.02 cm"),
            ("10 in in cm", "25.4 cm"),
            ("5 ft in in", "60 in"),
            ("100 c to f", "212 °F"),
            ("-40 f to c", "-40 °C"),
            ("0 k in celsius", "-273.15 °C"),
            ("1 h 30 min in min", "90 min"),
            ("5 km + 300 m", "5.3 km"),
            ("100 km / 5 km", "20"),
            ("2 * 3 kg", "6 kg"),
            ("100 km/h in mph", "62.1371192237 mph"),
            ("1.5 gb in mb", "1,500 MB"),
            ("1 GiB in MB", "1,073.741824 MB"),
            ("100 Mbit to MB", "12.5 MB"),
            ("2 acres in m2", "8,093.7128448 m²"),
        ] {
            assert_eq!(shown(sum), result, "{sum}");
        }
        for sum in ["10 km in kg", "5 km + 3 kg", "10 in cm", "20 c + 5 f"] {
            assert_eq!(shown(sum), "nothing", "{sum}");
        }
    }

    #[test]
    fn number_bases_go_both_ways() {
        for (sum, result) in [
            ("0xff", "255"),
            ("0b1010 + 1", "11"),
            ("255 in hex", "0xff"),
            ("0xff in bin", "0b11111111"),
            ("8 to octal", "0o10"),
            ("0x10 in dec", "16"),
        ] {
            assert_eq!(shown(sum), result, "{sum}");
        }
        assert_eq!(shown("2.5 in hex"), "nothing");
    }

    #[test]
    fn what_is_copied_has_neither_commas_nor_a_unit() {
        assert_eq!(answer("1500 km * 2").unwrap().1, "3000");
    }

    #[test]
    fn what_is_not_clearly_a_sum_is_left_to_the_other_plugins() {
        for text in [
            "7-zip",
            "7 zip",
            "office 365",
            "365",
            "3d",
            "50%",
            "10 km",
            "1password",
            "vs 2022",
            "c++ 20",
            "192.168.1.1",
            "3.5.1",
            "12:30",
            "5 in",
            "2 +",
            "2 + (",
            "(5",
            "1/0",
            "171!",
            ".",
            "0x",
            "0xfffffffffffffffffffff",
        ] {
            assert_eq!(shown(text), "nothing", "{text}");
        }
        assert_eq!(shown(&"(".repeat(5000)), "nothing");
        assert_eq!(
            shown(&format!("{}1", "-".repeat(MAX_LENGTH - 1))),
            "nothing"
        );
    }
}
