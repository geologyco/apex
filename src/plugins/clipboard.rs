//! Clipboard history: a view of the texts that were copied last, to copy one
//! again.
//!
//! Off unless the config turns it on, since it keeps what other programs
//! copy. It is only ever in memory, so quitting apex forgets it all, and what
//! a password manager marks as secret never gets here (see
//! `App::watches_clipboard` and the windows that call `App::copied`).

use std::collections::VecDeque;
use std::sync::Arc;

use crate::fuzzy::{Query, Target};
use crate::plugin::{Action, ActionResult, Aliases, Icon, NO_RESULTS, Note, Plugin};
use crate::plugin::{ResultItem, Stock};

use super::rows::{Row, Rows};

pub const ID: &str = "clipboard";

/// The payload of the row that opens the view. A copied text's own is a
/// number.
const VIEW: &str = "clipboard:history";

/// How many texts are kept, and how many bytes they may take together.
const MAX_TEXTS: usize = 100;
const MAX_BYTES: usize = 1 << 20;

/// The longest text that is kept at all, in bytes.
pub const MAX_TEXT: usize = 256 << 10;

/// How much of a text its row shows, and is matched, in characters.
const PREVIEW: usize = 120;

struct Entry {
    id: Arc<str>,
    text: Box<str>,
    /// Its beginning, on one line.
    preview: Arc<str>,
    matched: Target,
}

pub struct Clipboard {
    rows: Rows,
    icon: Arc<Icon>,
    /// The latest first.
    entries: VecDeque<Entry>,
    /// How many texts there have been, for the next one's id.
    count: usize,
}

impl Clipboard {
    pub fn new(aliases: Aliases) -> Self {
        let icon = Arc::new(Icon::glyph(Stock::Clipboard));
        Self {
            rows: Rows {
                plugin: ID,
                category: "Clipboard",
                rows: vec![Row::new(
                    VIEW,
                    "Clipboard History",
                    "copied paste pasteboard",
                    Some(icon.clone()),
                )],
                aliases,
            },
            icon,
            entries: VecDeque::new(),
            count: 0,
        }
    }

    fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| *e.id == *id)
    }
}

/// The beginning of a text, its lines and runs of spaces joined into one line.
fn preview(text: &str) -> String {
    // Enough to fill the row, however much of it is spaces.
    let start: String = text.trim_start().chars().take(PREVIEW * 4).collect();
    let line = start.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(PREVIEW).collect()
}

impl Plugin for Clipboard {
    fn id(&self) -> &'static str {
        ID
    }

    fn copied(&mut self, text: &str) {
        if text.trim().is_empty() || text.len() > MAX_TEXT {
            return;
        }
        // Copied again: it moves to the top.
        self.entries.retain(|e| *e.text != *text);
        self.count += 1;
        let preview = preview(text);
        self.entries.push_front(Entry {
            id: self.count.to_string().into(),
            text: text.into(),
            matched: Target::new(&preview),
            preview: preview.into(),
        });
        let mut bytes = 0;
        let fits = |e: &Entry| {
            bytes += e.text.len();
            bytes <= MAX_BYTES
        };
        let kept = self.entries.iter().take(MAX_TEXTS).map(fits);
        let kept = kept.take_while(|fits| *fits).count();
        self.entries.truncate(kept);
    }

    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        self.rows.query(q, out);
    }

    fn item_for(&mut self, payload: &str) -> Option<ResultItem> {
        self.rows.item_for(payload)
    }

    fn browse(&mut self, limit: usize, out: &mut Vec<ResultItem>) {
        self.rows.browse(limit, out);
    }

    fn takes_alias(&self, payload: &str) -> bool {
        payload == VIEW
    }

    fn has_view(&self, payload: &str) -> bool {
        payload == VIEW
    }

    fn view(&mut self, _payload: &str, q: &Query, out: &mut Vec<ResultItem>) -> Note {
        for e in &self.entries {
            let Some(score) = q.filter(&e.matched) else {
                continue;
            };
            let lines = e.text.trim_end().lines().count();
            out.push(ResultItem {
                plugin: ID,
                title: e.preview.clone(),
                badge: None,
                category: "".into(),
                subtitle: if lines > 1 {
                    format!("{lines} lines").into()
                } else {
                    "".into()
                },
                payload: e.id.clone(),
                score,
                icon: Some(self.icon.clone()),
            });
        }
        if self.entries.is_empty() {
            "Nothing has been copied yet".into()
        } else {
            NO_RESULTS
        }
    }

    fn verb(&self, item: &ResultItem) -> &'static str {
        if self.has_view(&item.payload) {
            "Open"
        } else {
            "Copy"
        }
    }

    fn activate(&mut self, item: &ResultItem, _args: &[String]) -> ActionResult {
        match self.find(&item.payload) {
            Some(e) => ActionResult::Copy(e.text.to_string()),
            None => ActionResult::Done,
        }
    }

    fn actions(&self, item: &ResultItem) -> Vec<Action> {
        let action = |id, label: &str| Action {
            id,
            label: label.to_string(),
        };
        let clear = action("clear", "Forget Everything");
        if self.has_view(&item.payload) {
            return vec![clear];
        }
        vec![
            action("copy", "Copy"),
            action("remove", "Remove from History"),
            clear,
        ]
    }

    fn run_action(&mut self, action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        match action_id {
            "copy" => return self.activate(item, args),
            "remove" => self.entries.retain(|e| e.id != item.payload),
            "clear" => self.entries.clear(),
            _ => {}
        }
        ActionResult::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(c: &mut Clipboard, q: &str) -> Vec<String> {
        let mut out = Vec::new();
        c.view(VIEW, &Query::new(q), &mut out);
        out.iter().map(|i| i.title.to_string()).collect()
    }

    #[test]
    fn the_last_copied_comes_first_and_only_once() {
        let mut c = Clipboard::new(Aliases::default());
        for text in ["one", "two", "  \n ", "one"] {
            c.copied(text);
        }
        assert_eq!(titles(&mut c, ""), ["one", "two"]);
        assert_eq!(titles(&mut c, "tw"), ["two"]);
    }

    #[test]
    fn a_row_shows_the_beginning_and_enter_copies_all_of_it() {
        let mut c = Clipboard::new(Aliases::default());
        let text = format!("  fn main() {{\n\t\tlet x = 1;\n}}\n{}", "x".repeat(500));
        c.copied(&text);
        let mut out = Vec::new();
        c.view(VIEW, &Query::new(""), &mut out);
        assert!(out[0].title.starts_with("fn main() { let x = 1; } xxx"));
        assert_eq!(out[0].title.chars().count(), PREVIEW);
        assert_eq!(out[0].subtitle, "4 lines");
        let ActionResult::Copy(copied) = c.activate(&out[0], &[]) else {
            panic!("not copied");
        };
        assert_eq!(copied, text);
    }

    #[test]
    fn it_only_ever_holds_so_much() {
        let mut c = Clipboard::new(Aliases::default());
        for i in 0..MAX_TEXTS + 20 {
            c.copied(&format!("text {i}"));
        }
        assert_eq!(c.entries.len(), MAX_TEXTS);
        // Large ones push the older ones out sooner, and too large a one is
        // not kept.
        for i in 0..6 {
            c.copied(&format!("{i}{}", "x".repeat(MAX_TEXT - 1)));
        }
        c.copied(&"y".repeat(MAX_TEXT + 1));
        assert!(c.entries.iter().map(|e| e.text.len()).sum::<usize>() <= MAX_BYTES);
        assert!(c.entries[0].text.starts_with('5'));
    }
}
