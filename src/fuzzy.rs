//! Small fzy-style fuzzy matcher shared by plugins.
//!
//! Scoring: dynamic programming over (query char, target char) with bonuses
//! for word starts, camelCase transitions, and consecutive runs; penalties
//! for gaps, leading offset, and target length.
//!
//! It runs for every entry on every keystroke, so it allocates nothing: a
//! [`Query`] is folded once per keystroke and a [`Target`] once ever, and a
//! name lacking one of the typed letters - most of them - is ruled out by
//! comparing two words of bits.

const BONUS_WORD_START: u8 = 32;
const BONUS_CAMEL: u8 = 24;
const BONUS_CONSECUTIVE: i32 = 16;
const PENALTY_GAP: i32 = 1;
const PENALTY_LEAD_CAP: i32 = 8;
const PENALTY_LENGTH_CAP: i32 = 8;

const NEG: i32 = i32::MIN / 2;

/// Names up to this long are scored on the stack. Hardly any are longer.
const SHORT: usize = 96;

/// What was typed, ready to be matched.
pub struct Query<'a> {
    /// As typed.
    pub text: &'a str,
    chars: Vec<char>,
    letters: u64,
}

impl<'a> Query<'a> {
    pub fn new(text: &'a str) -> Self {
        let chars: Vec<char> = text.chars().map(fold).collect();
        Self {
            text,
            letters: letters(&chars),
            chars,
        }
    }

    /// How well `target` matches, with nothing typed yet matching all alike.
    /// For lists that are shown whole until something is typed.
    pub fn filter(&self, target: &Target) -> Option<i32> {
        if self.chars.is_empty() {
            return Some(0);
        }
        target.score(self)
    }

    /// Whether `text`, in lower case already, is exactly what was typed.
    pub fn is(&self, text: &str) -> bool {
        text.chars().eq(self.chars.iter().copied())
    }
}

/// A name, ready to be matched against.
pub struct Target {
    chars: Box<[char]>,
    /// Per char, what matching it is worth for where it stands.
    bonus: Box<[u8]>,
    letters: u64,
}

impl Target {
    pub fn new(name: &str) -> Self {
        let chars: Box<[char]> = name.chars().map(fold).collect();
        Self {
            bonus: bonuses(name),
            letters: letters(&chars),
            chars,
        }
    }

    /// How well `query` matches; `None` when its letters are not all here in
    /// that order.
    pub fn score(&self, query: &Query) -> Option<i32> {
        let (qn, tn) = (query.chars.len(), self.chars.len());
        if qn == 0 || qn > tn || query.letters & !self.letters != 0 {
            return None;
        }
        if tn <= SHORT {
            let mut rows = [NEG; 2 * SHORT];
            let (m, g) = rows.split_at_mut(SHORT);
            self.fill(&query.chars, &mut m[..tn], &mut g[..tn])
        } else {
            let mut rows = vec![NEG; 2 * tn];
            let (m, g) = rows.split_at_mut(tn);
            self.fill(&query.chars, m, g)
        }
    }

    /// The scoring itself, a row per query char, each written over the last:
    ///
    /// - `m[j]`: best score with the char matched exactly at `j`
    /// - `g[j]`: best score with it matched at some `k <= j`, less the gap
    fn fill(&self, query: &[char], m: &mut [i32], g: &mut [i32]) -> Option<i32> {
        for (i, &q) in query.iter().enumerate() {
            // What the row above has one to the left.
            let (mut m_left, mut g_left) = (NEG, NEG);
            let mut best = NEG;
            for (j, (&c, &bonus)) in self.chars.iter().zip(&self.bonus).enumerate() {
                let above = (m[j], g[j]);
                let bonus = i32::from(bonus);
                m[j] = if c != q {
                    NEG
                } else if i == 0 {
                    bonus - (j as i32).min(PENALTY_LEAD_CAP)
                } else {
                    (g_left + bonus).max(m_left + BONUS_CONSECUTIVE.max(bonus))
                };
                best = m[j].max(best - PENALTY_GAP);
                g[j] = best;
                (m_left, g_left) = above;
            }
        }
        let best = m.iter().copied().max()?;
        let spare = (self.chars.len() - query.len()) as i32;
        (best > NEG / 2).then(|| best - (spare / 4).min(PENALTY_LENGTH_CAP))
    }
}

/// Lower case, one char for one, so that places in a name stay the same.
fn fold(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// A bit per letter and digit in `chars`; other chars share what is left.
fn letters(chars: &[char]) -> u64 {
    chars.iter().fold(0, |bits, &c| {
        bits | 1
            << match c {
                'a'..='z' => c as u32 - 'a' as u32,
                '0'..='9' => 26 + c as u32 - '0' as u32,
                _ => 36 + c as u32 % 28,
            }
    })
}

/// Per char of a name in its own case, what a match there is worth.
fn bonuses(name: &str) -> Box<[u8]> {
    // A name starts a word, as if a space came before it.
    let before = std::iter::once(' ').chain(name.chars());
    before
        .zip(name.chars())
        .map(|(prev, c)| {
            if matches!(prev, ' ' | '-' | '_' | '.' | '/' | '\\' | '(' | '[') {
                BONUS_WORD_START
            } else if prev.is_lowercase() && c.is_uppercase() {
                BONUS_CAMEL
            } else {
                0
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score_str(query: &str, target: &str) -> Option<i32> {
        Target::new(target).score(&Query::new(query))
    }

    /// The same, by the definition: every way to place the query, scored.
    fn by_hand(query: &str, target: &str) -> Option<i32> {
        fn place(q: &[char], t: &Target, last: Option<usize>, run: i32) -> Option<i32> {
            let Some((&c, rest)) = q.split_first() else {
                return Some(run);
            };
            let from = last.map_or(0, |l| l + 1);
            (from..t.chars.len())
                .filter(|&j| t.chars[j] == c)
                .filter_map(|j| {
                    let bonus = i32::from(t.bonus[j]);
                    let worth = match last {
                        None => bonus - (j as i32).min(PENALTY_LEAD_CAP),
                        Some(l) if l + 1 == j => bonus.max(BONUS_CONSECUTIVE),
                        Some(l) => bonus - (j - l - 1) as i32 * PENALTY_GAP,
                    };
                    place(rest, t, Some(j), run + worth)
                })
                .max()
        }
        let (q, t) = (Query::new(query), Target::new(target));
        let spare = t.chars.len().checked_sub(q.chars.len())? as i32;
        (!q.chars.is_empty())
            .then(|| place(&q.chars, &t, None, 0))?
            .map(|s| s - (spare / 4).min(PENALTY_LENGTH_CAP))
    }

    #[test]
    fn the_fast_way_agrees_with_the_definition() {
        let names = [
            "Visual Studio Code",
            "OneNote",
            "iTerm2",
            "GNU Image Manipulation Program",
            "Café-Bar (Ünïcode) ☕ 日本語",
            "a",
            "aaaaaaaa",
        ];
        for name in names {
            for query in [
                "a", "aa", "vsc", "note", "it2", "gimp", "é", "日語", "ode", "io c", "zz",
            ] {
                assert_eq!(
                    score_str(query, name),
                    by_hand(query, name),
                    "{query:?} in {name:?}"
                );
            }
        }
        // Longer than fits on the stack.
        let long = format!("{} needle", "hay ".repeat(60));
        assert_eq!(score_str("needle", &long), by_hand("needle", &long));
        assert_eq!(score_str("needles", &long), None);
    }

    #[test]
    fn an_alias_is_compared_whole_and_in_any_case() {
        assert!(Query::new("GH").is("gh"));
        assert!(!Query::new("g").is("gh"));
        assert!(!Query::new("ghx").is("gh"));
    }

    #[test]
    fn non_match_is_none() {
        assert_eq!(score_str("xyz", "Notepad"), None);
        assert_eq!(score_str("notepadd", "Notepad"), None);
        assert_eq!(score_str("", "Notepad"), None);
    }

    #[test]
    fn subsequence_matches() {
        assert!(score_str("np", "Notepad").is_some());
        assert!(score_str("notepad", "Notepad").is_some());
        assert!(score_str("vsc", "Visual Studio Code").is_some());
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(score_str("NOTE", "Notepad"), score_str("note", "Notepad"));
    }

    #[test]
    fn prefix_beats_scattered() {
        let prefix = score_str("note", "Notepad").unwrap();
        let scattered = score_str("note", "OneNote").unwrap();
        assert!(
            prefix > scattered,
            "prefix {prefix} vs scattered {scattered}"
        );
    }

    #[test]
    fn word_start_beats_middle() {
        let initials = score_str("vs", "Visual Studio").unwrap();
        let middle = score_str("vs", "Avast").unwrap();
        assert!(initials > middle, "initials {initials} vs middle {middle}");
    }

    #[test]
    fn shorter_target_wins_ties() {
        let short = score_str("term", "Terminal").unwrap();
        let long = score_str("term", "Terminal Preview Edition").unwrap();
        assert!(short > long, "short {short} vs long {long}");
    }

    #[test]
    fn initials_match_words() {
        assert!(score_str("gc", "Google Chrome").is_some());
        let initials = score_str("gc", "Google Chrome").unwrap();
        let plain = score_str("gc", "Logcat").unwrap();
        assert!(initials > plain, "initials {initials} vs plain {plain}");
    }
}
