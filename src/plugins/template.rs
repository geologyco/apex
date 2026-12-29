//! Links with `{placeholders}` in them, and the arguments those ask for.
//!
//! Raycast's spelling works - `{argument name="query" default="rust"}`, with
//! its modifiers (`| raw`) - and so does apex's original bare `{query}`. A
//! link that is a path may start with `~` and use `%NAME%` variables, and one
//! to a script passes whatever follows its path as arguments.

use crate::config;
use crate::plugin::Argument;
use crate::script;

/// The name shown for an unnamed argument: `{argument}`, or a bare `{}`.
const DEFAULT_ARG: &str = "query";

/// Most arguments a link can take, as in Raycast: each is a field in the
/// search bar, which has room for three beside the query. A placeholder for
/// any further argument is left in the link as written.
const MAX_ARGS: usize = 3;

/// What a link asks for, and where each answer goes.
pub struct Template<'a> {
    link: &'a str,
    holes: Vec<Placeholder>,
    /// Per hole, the argument it reads; `None` past [`MAX_ARGS`], where the
    /// placeholder is left as written.
    slots: Vec<Option<usize>>,
    /// Per argument, in order of first appearance: the name it goes by
    /// (`None` for an unnamed `{argument}`) and its default value.
    args: Vec<(Option<String>, Option<String>)>,
}

impl<'a> Template<'a> {
    pub fn parse(link: &'a str) -> Self {
        let holes = placeholders(link);
        let mut args: Vec<(Option<String>, Option<String>)> = Vec::new();
        let mut slots = Vec::with_capacity(holes.len());
        for hole in &holes {
            // A name seen before is the same argument; an unnamed one is
            // always a new one.
            let known = hole
                .name
                .as_ref()
                .and_then(|n| args.iter().position(|(a, _)| a.as_ref() == Some(n)));
            let slot = match known {
                Some(i) => Some(i),
                None if args.len() < MAX_ARGS => {
                    args.push((hole.name.clone(), None));
                    Some(args.len() - 1)
                }
                None => None,
            };
            // An argument keeps the first default any of its placeholders
            // gives.
            if let Some(i) = slot
                && args[i].1.is_none()
            {
                args[i].1 = hole.default.clone();
            }
            slots.push(slot);
        }
        Self {
            link,
            holes,
            slots,
            args,
        }
    }

    /// The fields to show for this link, in order.
    pub fn arguments(&self) -> Vec<Argument> {
        self.args
            .iter()
            .map(|(name, default)| Argument {
                name: match name {
                    Some(n) if !n.is_empty() => n.clone(),
                    _ => DEFAULT_ARG.to_string(),
                },
                required: default.is_none(),
            })
            .collect()
    }

    /// Whether `values` leaves a required argument empty.
    pub fn missing(&self, values: &[String]) -> bool {
        self.args.iter().enumerate().any(|(i, (_, default))| {
            default.is_none() && values.get(i).is_none_or(|v| v.is_empty())
        })
    }

    /// What argument `i` comes to: what was typed, else its default.
    pub fn value<'v>(&'v self, values: &'v [String], i: usize) -> &'v str {
        match values.get(i) {
            Some(v) if !v.is_empty() => v,
            _ => self.args[i].1.as_deref().unwrap_or(""),
        }
    }

    /// The link with each placeholder replaced by its argument's value, or
    /// by the default when that was left empty.
    ///
    /// Percent-encodes only for URLs, unless a modifier says otherwise: a
    /// file path argument must keep its spaces and backslashes intact. A
    /// link that is a path rather than a URI has `~` and `%NAME%` expanded.
    pub fn fill(&self, values: &[String]) -> String {
        let all = 0..self.link.len();
        self.render(all, values, self.link.contains("://"), !is_uri(self.link))
    }

    /// `range` of the link with the placeholders in it filled in. `encode`
    /// percent-encodes the values; `expand` expands what the link itself
    /// spells out - a `~` the range starts with, and `%NAME%` variables -
    /// but never a value that was typed.
    pub fn render(
        &self,
        range: std::ops::Range<usize>,
        values: &[String],
        encode: bool,
        expand: bool,
    ) -> String {
        let mut out = String::with_capacity(range.len());
        let mut copied = range.start;
        for (hole, slot) in self.holes.iter().zip(&self.slots) {
            let Some(i) = *slot else { continue };
            if hole.span.start < range.start || hole.span.end > range.end {
                continue;
            }
            let first = copied == range.start;
            out.push_str(&self.literal(copied..hole.span.start, first, expand));
            out.push_str(&hole.render(self.value(values, i), encode));
            copied = hole.span.end;
        }
        let first = copied == range.start;
        out.push_str(&self.literal(copied..range.end, first, expand));
        out
    }

    /// Text the link spells out itself, expanded when `expand`: `%NAME%`
    /// variables, and a leading `~` when it is the `first` text of its part.
    pub fn literal(&self, span: std::ops::Range<usize>, first: bool, expand: bool) -> String {
        let text = &self.link[span];
        match (expand, first) {
            (false, _) => text.to_string(),
            (true, true) => config::expand_env(&config::expand_home(text)),
            (true, false) => config::expand_env(text),
        }
    }

    /// Where the script is, if the link runs one: a path ending in a
    /// script's extension (see [`crate::script`]), then its arguments. The
    /// path runs to the first word that ends in one, so it needs no quotes
    /// even with spaces in it; quotes around it work too.
    pub fn script(&self) -> Option<ScriptLink> {
        let link = self.link;
        if is_uri(link) {
            return None;
        }
        if let Some(rest) = link.strip_prefix('"') {
            let end = 1 + rest.find('"')?;
            return script::is_script(&link[1..end]).then_some(ScriptLink {
                path: 1..end,
                args: end + 1,
            });
        }
        link.char_indices()
            .filter(|(_, c)| c.is_whitespace())
            .map(|(i, _)| i)
            .chain([link.len()])
            .find(|&end| script::is_script(&link[..end]))
            .map(|end| ScriptLink {
                path: 0..end,
                args: end,
            })
    }

    /// The link from `from` on, as a script's arguments: split at spaces
    /// the way a command line is, except inside double quotes, which come
    /// off. A placeholder never splits, and neither does the value typed for
    /// it: a value with spaces in it stays one argument. `%NAME%` variables
    /// the link spells out are expanded; typed values never are.
    pub fn argv(&self, from: usize, values: &[String]) -> Vec<String> {
        let mut args = Vec::new();
        // The argument being read, once one has begun, and link text of it
        // still to be expanded into it.
        let mut arg: Option<String> = None;
        let mut text = String::new();
        let mut quoted = false;
        let mut holes = self
            .holes
            .iter()
            .zip(&self.slots)
            .skip_while(|(hole, _)| hole.span.start < from)
            .peekable();
        let mut i = from;
        while let Some(c) = self.link[i..].chars().next() {
            if let Some((hole, slot)) = holes.next_if(|(hole, _)| hole.span.start == i) {
                let a = arg.get_or_insert_with(String::new);
                a.push_str(&config::expand_env(&std::mem::take(&mut text)));
                match *slot {
                    Some(n) => a.push_str(&hole.render(self.value(values, n), false)),
                    // Past MAX_ARGS: as written.
                    None => a.push_str(&self.link[hole.span.clone()]),
                }
                i = hole.span.end;
                continue;
            }
            i += c.len_utf8();
            if c.is_whitespace() && !quoted {
                if let Some(mut a) = arg.take() {
                    a.push_str(&config::expand_env(&std::mem::take(&mut text)));
                    args.push(a);
                }
                continue;
            }
            // A quote begins an argument too, so `""` passes an empty one.
            if arg.is_none() {
                arg = Some(String::new());
            }
            if c == '"' {
                quoted = !quoted;
            } else {
                text.push(c);
            }
        }
        if let Some(mut a) = arg {
            a.push_str(&config::expand_env(&text));
            args.push(a);
        }
        args
    }
}

/// Where the parts of a link that runs a script are.
pub struct ScriptLink {
    /// The script's path, without any quotes around it.
    pub path: std::ops::Range<usize>,
    /// Where its arguments begin.
    pub args: usize,
}

/// A `{...}` in a link that reads an argument.
#[derive(Debug, PartialEq)]
pub struct Placeholder {
    /// Where it sits in the link, braces included.
    span: std::ops::Range<usize>,
    /// The argument it reads: placeholders sharing a name share a value. An
    /// unnamed `{argument}` (`None`) is an argument of its own.
    name: Option<String>,
    /// Substituted when the argument is left empty, which makes it optional.
    default: Option<String>,
    modifiers: Vec<Modifier>,
}

impl Placeholder {
    /// Read the text between a pair of braces. Raycast's spelling is the
    /// word `argument` and then `key="value"` attributes; anything else is
    /// apex's original bare form, where the token itself is the name -
    /// except a GUID, which is a shell folder (`shell:::{...}`), not a
    /// question.
    pub fn parse(inner: &str, span: std::ops::Range<usize>) -> Option<Self> {
        let (head, modifiers) = split_modifiers(inner);
        let head = head.trim();
        let modifiers = modifiers.split('|').filter_map(Modifier::parse).collect();
        let (keyword, attrs) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
        if keyword.eq_ignore_ascii_case("argument") {
            let attrs = attributes(attrs);
            let get = |key: &str| {
                attrs
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(_, v)| v.to_string())
            };
            Some(Self {
                span,
                name: get("name"),
                default: get("default"),
                modifiers,
            })
        } else if is_guid(head) {
            None
        } else {
            Some(Self {
                span,
                name: Some(head.to_string()),
                default: None,
                modifiers,
            })
        }
    }

    /// What goes into the link in place of this placeholder.
    pub fn render(&self, value: &str, url: bool) -> String {
        let mut out = value.to_string();
        // A URL percent-encodes by default; `raw` opts out, and an explicit
        // `percent-encode` has already done it.
        let mut formatted = false;
        for m in &self.modifiers {
            match m {
                Modifier::Raw => formatted = true,
                Modifier::Encode => {
                    out = percent_encode(&out);
                    formatted = true;
                }
                Modifier::Trim => out = out.trim().to_string(),
                Modifier::Upper => out = out.to_uppercase(),
                Modifier::Lower => out = out.to_lowercase(),
            }
        }
        if url && !formatted {
            percent_encode(&out)
        } else {
            out
        }
    }
}

/// A Raycast modifier, written after a `|` in a placeholder
/// (`{argument | raw}`): a transform applied to the value before it goes
/// into the link.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modifier {
    /// Substitute the value as typed, even into a URL.
    Raw,
    /// Percent-encode the value, even into a path.
    Encode,
    Trim,
    Upper,
    Lower,
}

impl Modifier {
    /// `None` for a modifier apex does not know, which is then ignored: a
    /// link written for Raycast still opens.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "raw" => Some(Self::Raw),
            "percent-encode" => Some(Self::Encode),
            "trim" => Some(Self::Trim),
            "uppercase" => Some(Self::Upper),
            "lowercase" => Some(Self::Lower),
            _ => None,
        }
    }
}

/// Every placeholder in `link`, in order. A `{` inside a pair restarts it,
/// so `{{query}}` reads `query` and leaves the outer braces as they are.
pub fn placeholders(link: &str) -> Vec<Placeholder> {
    let mut out = Vec::new();
    let mut open = None;
    for (i, c) in link.char_indices() {
        match c {
            '{' => open = Some(i),
            '}' => {
                if let Some(start) = open.take()
                    && let Some(p) = Placeholder::parse(&link[start + 1..i], start..i + 1)
                {
                    out.push(p);
                }
            }
            _ => {}
        }
    }
    out
}

/// Split a placeholder at its first `|`: what it reads, and the modifiers.
/// A `|` inside a quoted attribute value does not count; a quote counts as
/// one only straight after `=`, so an apostrophe in a bare name is just a
/// letter.
pub fn split_modifiers(inner: &str) -> (&str, &str) {
    let mut quote = None;
    let mut prev = ' ';
    for (i, c) in inner.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') && prev == '=' => quote = Some(c),
            None if c == '|' => return (&inner[..i], &inner[i + 1..]),
            None => {}
        }
        if !c.is_whitespace() {
            prev = c;
        }
    }
    (inner, "")
}

/// The `key=value` pairs of a Raycast placeholder, each value in either
/// quote style or bare.
pub fn attributes(mut s: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    while let Some(eq) = s.find('=') {
        // The key is the word right before the `=`, so stray text ahead of
        // it costs only itself.
        let key = s[..eq].split_whitespace().next_back().unwrap_or("");
        let rest = s[eq + 1..].trim_start();
        let (value, after) = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => match rest[1..].find(q) {
                Some(end) => (&rest[1..1 + end], &rest[2 + end..]),
                None => (&rest[1..], ""),
            },
            _ => {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                (&rest[..end], &rest[end..])
            }
        };
        out.push((key, value));
        s = after;
    }
    out
}

/// Whether `s` is a GUID, such as the `20D04FE0-3AEA-1069-A2D8-08002B30309D`
/// in `shell:::{...}` (This PC).
pub fn is_guid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// Whether a link is a URI - `https://...`, `mailto:...`, `shell:...` -
/// rather than a path, which apex expands. A drive letter is no scheme.
pub fn is_uri(link: &str) -> bool {
    link.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

pub fn percent_encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len() + 8);
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(name: &str, required: bool) -> Argument {
        Argument {
            name: name.to_string(),
            required,
        }
    }

    fn args_of(link: &str) -> Vec<Argument> {
        Template::parse(link).arguments()
    }

    fn fill(link: &str, values: &[&str]) -> String {
        let values: Vec<String> = values.iter().map(|v| v.to_string()).collect();
        Template::parse(link).fill(&values)
    }

    #[test]
    fn both_spellings_of_a_placeholder_take_an_argument() {
        // apex's original bare token, named by its text.
        assert_eq!(
            args_of("https://x.dev/s?q={query}"),
            vec![arg("query", true)]
        );
        // Raycast's, named by an attribute in either quote style, or bare.
        assert_eq!(
            args_of(r#"https://giphy.com/search/{argument name="search"}"#),
            vec![arg("search", true)]
        );
        assert_eq!(
            args_of("https://x.dev/{argument name='a b'}"),
            vec![arg("a b", true)]
        );
        assert_eq!(
            args_of("https://x.dev/{argument name=q}"),
            vec![arg("q", true)]
        );
        // Unnamed: Raycast's `{argument}`, or apex's empty `{}`.
        assert_eq!(
            args_of("https://x.dev/{argument}"),
            vec![arg(DEFAULT_ARG, true)]
        );
        assert_eq!(args_of("https://x.dev/{}"), vec![arg(DEFAULT_ARG, true)]);
        // No placeholder, no argument; an unclosed brace is just a brace.
        assert!(args_of("https://x.dev").is_empty());
        assert!(args_of("no closing {brace").is_empty());
    }

    #[test]
    fn a_shared_name_is_one_argument_and_three_is_the_most() {
        // One name, one field, however often it appears and in either form.
        assert_eq!(
            args_of(r#"https://x.dev/{q}?also={argument name="q"}"#),
            vec![arg("q", true)]
        );
        // Distinct names in order of first appearance.
        assert_eq!(
            args_of("https://github.com/{user}/{repo}"),
            vec![arg("user", true), arg("repo", true)]
        );
        // Each unnamed `{argument}` is a field of its own.
        assert_eq!(args_of("https://x.dev/{argument}/{argument}").len(), 2);
        // Past three, a placeholder is left as written.
        let link = "https://x.dev/{a}/{b}/{c}/{d}";
        assert_eq!(args_of(link).len(), MAX_ARGS);
        assert_eq!(fill(link, &["1", "2", "3"]), "https://x.dev/1/2/3/{d}");
    }

    #[test]
    fn a_default_makes_an_argument_optional() {
        let link = r#"https://translate.google.com/?sl={argument name="from" default="auto"}&tl={argument name="to"}"#;
        assert_eq!(args_of(link), vec![arg("from", false), arg("to", true)]);
        // Left empty, it fills in; typed, the typed value wins.
        assert_eq!(
            fill(link, &["", "de"]),
            "https://translate.google.com/?sl=auto&tl=de"
        );
        assert_eq!(
            fill(link, &["fr", "de"]),
            "https://translate.google.com/?sl=fr&tl=de"
        );
        // Only an argument with no default stops the link opening.
        let t = Template::parse(link);
        assert!(t.missing(&["fr".into(), String::new()]));
        assert!(!t.missing(&[String::new(), "de".into()]));
        assert_eq!(
            args_of(r#"https://x.dev/{argument default="x"}"#),
            vec![arg(DEFAULT_ARG, false)]
        );
    }

    #[test]
    fn fill_encodes_urls_but_not_paths() {
        assert_eq!(
            fill("https://x.dev/s?q={query}", &["rust lang&c"]),
            "https://x.dev/s?q=rust%20lang%26c"
        );
        assert_eq!(
            fill(r"C:\notes\{name}.md", &["my file"]),
            r"C:\notes\my file.md"
        );
        assert_eq!(fill("https://x.dev", &["ignored"]), "https://x.dev");
    }

    #[test]
    fn fill_replaces_every_occurrence_of_the_token() {
        assert_eq!(
            fill("https://x.dev/{q}?also={q}", &["a b"]),
            "https://x.dev/a%20b?also=a%20b"
        );
    }

    #[test]
    fn modifiers_transform_the_value_before_it_goes_in() {
        // The default encodes a slash; `raw` keeps it, for a path in a URL.
        assert_eq!(
            fill("https://github.com/{repo}", &["rust-lang/rust"]),
            "https://github.com/rust-lang%2Frust"
        );
        assert_eq!(
            fill(
                r#"https://github.com/{argument name="repo" | raw}"#,
                &["rust-lang/rust"]
            ),
            "https://github.com/rust-lang/rust"
        );
        // `percent-encode` encodes even where the link is not a URL.
        assert_eq!(
            fill(
                "mailto:me@x.dev?subject={s | percent-encode}",
                &["hi there"]
            ),
            "mailto:me@x.dev?subject=hi%20there"
        );
        // They chain in order, and the URL's own encoding comes last.
        assert_eq!(
            fill("https://x.dev/{q | trim | uppercase}", &["  ab c "]),
            "https://x.dev/AB%20C"
        );
        assert_eq!(
            fill("https://x.dev/{q|lowercase}", &["ABC"]),
            "https://x.dev/abc"
        );
        // An unknown modifier is ignored, and does not muddle the name.
        assert_eq!(
            args_of(r#"https://x.dev/{argument name="q" | json-stringify}"#),
            vec![arg("q", true)]
        );
        // A `|` inside a quoted value is part of the value.
        assert_eq!(
            args_of(r#"https://x.dev/{argument name="a|b"}"#),
            vec![arg("a|b", true)]
        );
    }

    #[test]
    fn a_guid_is_a_shell_folder_not_an_argument() {
        let this_pc = "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
        assert!(args_of(this_pc).is_empty());
        assert_eq!(fill(this_pc, &[]), this_pc);
        // In doubled braces, the inner pair is the placeholder.
        assert_eq!(fill("https://x.dev/{{q}}", &["v"]), "https://x.dev/{v}");
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    fn home() -> String {
        config::expand_home("~")
    }

    /// A script link's path and arguments, as running it would pass them -
    /// without running it.
    fn script_of(link: &str, values: &[&str]) -> Option<(String, Vec<String>)> {
        let values = strings(values);
        let t = Template::parse(link);
        let s = t.script()?;
        Some((
            t.render(s.path.clone(), &values, false, true),
            t.argv(s.args, &values),
        ))
    }

    #[test]
    fn a_link_to_a_script_splits_into_its_path_and_arguments() {
        // The path runs to its extension, spaces and all.
        assert_eq!(
            script_of(r"C:\My Scripts\deploy.ps1 -Env prod", &[]),
            Some((
                r"C:\My Scripts\deploy.ps1".to_string(),
                strings(&["-Env", "prod"])
            ))
        );
        // Quotes around it work too.
        assert_eq!(
            script_of(r#""C:\My Scripts\x.py" one"#, &[]),
            Some((r"C:\My Scripts\x.py".to_string(), strings(&["one"])))
        );
        assert_eq!(
            script_of(r"D:\sync.sh", &[]),
            Some((r"D:\sync.sh".to_string(), Vec::new()))
        );
        // A URL to a script is a download, and a program is no script.
        assert_eq!(script_of("https://x.dev/install.sh", &[]), None);
        assert_eq!(script_of(r"C:\tools\app.exe --flag", &[]), None);
        assert_eq!(script_of(r"C:\notes", &[]), None);
    }

    #[test]
    fn script_arguments_split_like_a_command_line_but_values_never_do() {
        let link = r#"C:\s\x.ps1 -Msg {argument name="msg"} --tag "two words" "" -Who "Hi {argument name="who"}!""#;
        let (_, args) = script_of(link, &["hello world", "Bo"]).unwrap();
        assert_eq!(
            args,
            strings(&[
                "-Msg",
                "hello world",
                "--tag",
                "two words",
                "",
                "-Who",
                "Hi Bo!"
            ])
        );
        // Modifiers apply; a script argument is never percent-encoded
        // unless asked.
        let (_, args) =
            script_of("C:\\s\\x.sh {q | uppercase} {q | percent-encode}", &["a b"]).unwrap();
        assert_eq!(args, strings(&["A B", "a%20b"]));
    }

    #[test]
    fn a_path_may_start_with_home_and_name_environment_variables() {
        let var = if cfg!(windows) { "SystemRoot" } else { "HOME" };
        let root = std::env::var(var).unwrap();
        assert_eq!(
            script_of(r"~\dotfiles\scripts\flush-dns.ps1", &[])
                .unwrap()
                .0,
            format!(r"{}\dotfiles\scripts\flush-dns.ps1", home())
        );
        // In the link's own text, the path and the arguments alike; never
        // in a typed value.
        assert_eq!(
            script_of(
                &format!(r#"%{var}%\x.py %{var}%\log {{argument name="dir"}}"#),
                &["%PATH%"]
            ),
            Some((
                format!(r"{root}\x.py"),
                vec![format!(r"{root}\log"), "%PATH%".to_string()]
            ))
        );
        // Plain path links expand too; URIs never do.
        assert_eq!(fill(r"~\Downloads", &[]), format!(r"{}\Downloads", home()));
        assert_eq!(fill("~", &[]), home());
        assert_eq!(fill(r"~user\x", &[]), r"~user\x");
        for uri in ["https://x.dev/~me/%PATH%", "mailto:a@b.c?subject=%PATH%"] {
            assert_eq!(fill(uri, &[]), uri);
        }
        assert_eq!(
            fill(r"C:\notes\{name}.md", &["%PATH%"]),
            r"C:\notes\%PATH%.md"
        );
    }

    #[test]
    fn uris_are_told_from_paths() {
        for uri in [
            "https://x.dev",
            "mailto:a@b.c",
            "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
            "ms-settings:display",
        ] {
            assert!(is_uri(uri), "{uri}");
        }
        for path in [
            r"C:\tools\x.ps1",
            r"~\x.sh",
            r"%USERPROFILE%\x",
            r"\\server\share\x.bat",
            "notes",
        ] {
            assert!(!is_uri(path), "{path}");
        }
    }
}
