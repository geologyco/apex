//! What the machine itself can be told to do: lock, sleep, restart and the
//! like. How is up to [`crate::system`]. Those that close everything ask
//! first, in the actions panel.

use std::sync::Arc;

use crate::fuzzy::Query;
use crate::plugin::{Action, ActionResult, Aliases, Icon, Plugin, ResultItem, Stock};
use crate::system;

use super::rows::{Row, Rows};

pub const ID: &str = "system";

/// What [`system::run`] does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Lock,
    Sleep,
    LogOut,
    Restart,
    ShutDown,
    EmptyTrash,
}

const ASK: &str = "ask";
const DO_IT: &str = "do_it";

pub struct System(Rows);

impl System {
    pub fn new(aliases: Aliases) -> Self {
        let row = |id, label, keywords, icon| {
            Row::new(id, label, keywords, Some(Arc::new(Icon::glyph(icon))))
        };
        Self(Rows {
            plugin: ID,
            category: "System",
            rows: vec![
                row("system:lock", "Lock Screen", "secure away", Stock::Lock),
                row(
                    "system:sleep",
                    "Sleep",
                    "suspend standby hibernate",
                    Stock::Sleep,
                ),
                row(
                    "system:logout",
                    "Log Out",
                    "logoff sign out signout exit session",
                    Stock::LogOut,
                ),
                row("system:restart", "Restart", "reboot", Stock::Restart),
                row(
                    "system:shutdown",
                    "Shut Down",
                    "shutdown power off poweroff turn off",
                    Stock::Power,
                ),
                row(
                    "system:trash",
                    "Empty Trash",
                    "recycle bin delete clean",
                    Stock::Trash,
                ),
            ],
            aliases,
        })
    }
}

/// The command a row stands for, and whether it closes or deletes things.
fn command(payload: &str) -> Option<(Command, bool)> {
    Some(match payload {
        "system:lock" => (Command::Lock, false),
        "system:sleep" => (Command::Sleep, false),
        "system:logout" => (Command::LogOut, true),
        "system:restart" => (Command::Restart, true),
        "system:shutdown" => (Command::ShutDown, true),
        "system:trash" => (Command::EmptyTrash, true),
        _ => return None,
    })
}

impl Plugin for System {
    fn id(&self) -> &'static str {
        ID
    }

    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        self.0.query(q, out);
    }

    fn item_for(&mut self, payload: &str) -> Option<ResultItem> {
        self.0.item_for(payload)
    }

    fn browse(&mut self, limit: usize, out: &mut Vec<ResultItem>) {
        self.0.browse(limit, out);
    }

    fn takes_alias(&self, _payload: &str) -> bool {
        true
    }

    fn verb(&self, _item: &ResultItem) -> &'static str {
        "Run"
    }

    fn activate(&mut self, item: &ResultItem, args: &[String]) -> ActionResult {
        self.run_action(ASK, item, args)
    }

    fn actions(&self, item: &ResultItem) -> Vec<Action> {
        vec![Action {
            id: ASK,
            label: item.title.to_string(),
        }]
    }

    fn run_action(&mut self, action_id: &str, item: &ResultItem, _args: &[String]) -> ActionResult {
        let Some((command, drastic)) = command(&item.payload) else {
            return ActionResult::Done;
        };
        if action_id == ASK && drastic {
            // Enter pressed twice, out of habit, must not do it.
            return ActionResult::Choose(vec![
                Action {
                    id: "cancel",
                    label: "Cancel".to_string(),
                },
                Action {
                    id: DO_IT,
                    label: item.title.to_string(),
                },
            ]);
        }
        if (action_id == ASK || action_id == DO_IT) && system::run(command) {
            return ActionResult::Close;
        }
        // Called off, or it did not work: stay, so that shows.
        ActionResult::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_closes_everything_asks_first_and_enter_twice_calls_it_off() {
        let mut system = System::new(Aliases::default());
        for id in [
            "system:logout",
            "system:restart",
            "system:shutdown",
            "system:trash",
        ] {
            let item = system.item_for(id).unwrap();
            let ActionResult::Choose(actions) = system.activate(&item, &[]) else {
                panic!("{id} did not ask");
            };
            assert_eq!(actions[0].id, "cancel", "{id}");
            assert_eq!(actions[1].label, *item.title, "{id}");
            // Nothing is run by the first of them.
            assert!(matches!(
                system.run_action(actions[0].id, &item, &[]),
                ActionResult::Done
            ));
        }
    }

    #[test]
    fn they_are_found_by_what_other_systems_call_them() {
        let mut system = System::new(Aliases::default());
        for (typed, id) in [
            ("reboot", "system:restart"),
            ("power off", "system:shutdown"),
            ("suspend", "system:sleep"),
            ("sign out", "system:logout"),
            ("recycle", "system:trash"),
            ("lock", "system:lock"),
        ] {
            let mut out = Vec::new();
            system.query(&Query::new(typed), &mut out);
            out.sort_by_key(|i| std::cmp::Reverse(i.score));
            assert_eq!(out.first().map(|i| &*i.payload), Some(id), "{typed}");
        }
    }
}
