//! The window switcher: a view of the windows that are open, to jump to one
//! by its title or its app.
//!
//! They are asked for each time the view opens, from [`crate::switcher`], and
//! forgotten when it closes: nothing keeps track of them in between.

use std::sync::Arc;

use crate::fuzzy::{Query, Target};
use crate::plugin::{Action, ActionResult, Aliases, Icon, Note, Plugin, ResultItem, Stock};
use crate::switcher;

use super::rows::{Row, Rows};

pub const ID: &str = "windows";

/// The payload of the row that opens the view. A window's own is what the
/// system calls it by, which this is not.
const VIEW: &str = "windows:switch";

/// A window that is open.
pub struct Open {
    /// What [`switcher::focus`] finds it by.
    pub id: Arc<str>,
    pub title: Arc<str>,
    /// The name of its app.
    pub app: Arc<str>,
    pub icon: Option<Arc<Icon>>,
}

pub struct Windows {
    rows: Rows,
    icon: Arc<Icon>,
    /// While the view is open.
    open: Option<Vec<(Open, Target)>>,
}

impl Windows {
    pub fn new(aliases: Aliases) -> Self {
        let icon = Arc::new(Icon::glyph(Stock::Windows));
        Self {
            rows: Rows {
                plugin: ID,
                category: "Windows",
                rows: vec![Row::new(
                    VIEW,
                    "Switch Windows",
                    "open window switcher focus jump alt tab",
                    Some(icon.clone()),
                )],
                aliases,
            },
            icon,
            open: None,
        }
    }
}

impl Plugin for Windows {
    fn id(&self) -> &'static str {
        ID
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
        let open = self.open.get_or_insert_with(|| {
            let windows = switcher::list().into_iter();
            windows
                .map(|w| {
                    let matched = Target::new(&format!("{} {}", w.app, w.title));
                    (w, matched)
                })
                .collect()
        });
        for (window, matched) in open {
            let Some(score) = q.filter(matched) else {
                continue;
            };
            let untitled = window.title.is_empty();
            let title = if untitled { &window.app } else { &window.title };
            out.push(ResultItem {
                plugin: ID,
                title: title.clone(),
                badge: None,
                category: "".into(),
                subtitle: window.app.to_string().into(),
                payload: window.id.clone(),
                score,
                icon: Some(window.icon.as_ref().unwrap_or(&self.icon).clone()),
            });
        }
        if q.text.is_empty() {
            "No windows are open".into()
        } else {
            crate::plugin::NO_RESULTS
        }
    }

    fn view_closed(&mut self) {
        self.open = None;
    }

    fn verb(&self, item: &ResultItem) -> &'static str {
        if self.has_view(&item.payload) {
            "Open"
        } else {
            "Switch"
        }
    }

    fn activate(&mut self, item: &ResultItem, _args: &[String]) -> ActionResult {
        if switcher::focus(&item.payload) {
            // Not recorded: the window will be another one next time.
            ActionResult::Dismiss
        } else {
            // Gone since: list what there is now.
            self.open = None;
            ActionResult::Done
        }
    }

    fn actions(&self, item: &ResultItem) -> Vec<Action> {
        if self.has_view(&item.payload) {
            return Vec::new();
        }
        vec![Action {
            id: "switch",
            label: "Switch to Window".to_string(),
        }]
    }

    fn run_action(&mut self, _action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        self.activate(item, args)
    }
}
