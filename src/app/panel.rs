//! What opens over the list: the actions panel, a one-line prompt and a form.

use super::*;

impl App {
    /// Open the actions panel for the selected result.
    pub fn open_actions(&mut self) -> bool {
        let Some(item) = self.results.get(self.selected) else {
            return false;
        };
        // The sources view is about turning things on and off, not running
        // them, so it offers only that. Elsewhere the owning plugin's actions
        // come first; rows the shell builds itself - source folders - have no
        // owning plugin and still get the shell-level action below, so a
        // missing plugin means "no plugin actions", not "no panel".
        let mut actions = if self.listing == Listing::Manage {
            Vec::new()
        } else {
            self.plugins
                .iter()
                .find(|p| p.id() == item.plugin)
                .map(|p| p.actions(item))
                .unwrap_or_default()
        };
        // Shell-level, so it is offered on every row whatever produced it,
        // rather than each plugin reimplementing the same entry.
        match self.listing {
            Listing::Manage => {
                let off = self.hidden.has(item.plugin, &item.payload);
                let source = self.section_title(self.selected);
                actions.push(Action {
                    id: ACTION_TOGGLE,
                    label: if off { "Turn On" } else { "Turn Off" }.to_string(),
                });
                actions.push(Action {
                    id: ACTION_SOURCE_OFF,
                    label: format!("Turn Off All in {source}"),
                });
                actions.push(Action {
                    id: ACTION_SOURCE_ON,
                    label: format!("Turn On All in {source}"),
                });
            }
            Listing::Hidden => actions.push(Action {
                id: ACTION_UNHIDE,
                label: "Unhide".to_string(),
            }),
            Listing::Sources => actions.push(Action {
                id: ACTION_REMOVE_SOURCE,
                label: "Remove Source Folder".to_string(),
            }),
            Listing::Normal => actions.push(Action {
                id: ACTION_HIDE,
                label: "Hide from Apex".to_string(),
            }),
        }
        // A fresh panel: nothing to go back to yet.
        self.actions_return = None;
        self.mode = Mode::Actions {
            actions,
            selected: 0,
        };
        true
    }

    /// Esc in a panel. A form or prompt that was opened from the actions
    /// panel goes back to that panel (as it was); anything else returns to
    /// search.
    pub fn close_panel(&mut self) {
        let back = match self.mode {
            Mode::Form { .. } | Mode::TextInput { .. } => self.actions_return.take(),
            _ => None,
        };
        self.actions_return = None;
        self.mode = match back {
            Some((actions, selected)) => Mode::Actions { actions, selected },
            None => Mode::Search,
        };
    }

    pub fn panel_move(&mut self, delta: i32) {
        if let Mode::Actions { actions, selected } = &mut self.mode {
            let len = actions.len() as i32;
            *selected = ((*selected as i32 + delta).rem_euclid(len)) as usize;
        }
    }

    /// Run the highlighted panel action.
    pub fn run_panel_action(&mut self) -> UiOutcome {
        let (action_id, panel) = match &self.mode {
            Mode::Actions { actions, selected } => {
                (actions[*selected].id, (actions.clone(), *selected))
            }
            _ => return UiOutcome::Stay,
        };
        // Shell-level actions never reach a plugin.
        match action_id {
            ACTION_HIDE => {
                self.set_hidden(self.selected..self.selected + 1, true);
                return UiOutcome::Stay;
            }
            ACTION_UNHIDE => {
                self.set_hidden(self.selected..self.selected + 1, false);
                return UiOutcome::Stay;
            }
            ACTION_REMOVE_SOURCE => {
                self.remove_source();
                return UiOutcome::Stay;
            }
            ACTION_TOGGLE => {
                self.toggle_selected();
                return UiOutcome::Stay;
            }
            ACTION_SOURCE_OFF => {
                self.set_source(true);
                return UiOutcome::Stay;
            }
            ACTION_SOURCE_ON => {
                self.set_source(false);
                return UiOutcome::Stay;
            }
            _ => {}
        }
        let args = self.arg_values();
        let result = self.dispatch(|p, item| p.run_action(action_id, item, &args));
        let outcome = self.apply(result);
        // The action opened a form or a prompt: remember the panel it came
        // from, so Esc there goes back to it rather than closing everything.
        if matches!(self.mode, Mode::Form { .. } | Mode::TextInput { .. }) {
            self.actions_return = Some(panel);
        }
        outcome
    }

    /// Commit the text-input buffer to its plugin action.
    pub fn submit_text_input(&mut self) -> UiOutcome {
        let (action_id, text) = match &self.mode {
            Mode::TextInput {
                action_id, buffer, ..
            } => (*action_id, buffer.text().trim().to_string()),
            _ => return UiOutcome::Stay,
        };
        let result = self.dispatch(|p, item| p.submit_text(action_id, item, &text));
        self.apply(result)
    }

    pub(super) fn dispatch(
        &mut self,
        f: impl FnOnce(&mut Box<dyn Plugin>, &ResultItem) -> ActionResult,
    ) -> ActionResult {
        let Some(item) = self.results.get(self.selected) else {
            return ActionResult::Done;
        };
        for p in &mut self.plugins {
            if p.id() == item.plugin {
                return f(p, item);
            }
        }
        ActionResult::Done
    }

    pub(super) fn apply(&mut self, result: ActionResult) -> UiOutcome {
        match result {
            ActionResult::Done => {
                self.mode = Mode::Search;
                // Re-query so alias badges/ordering reflect the change.
                self.requery();
                UiOutcome::Stay
            }
            ActionResult::Close => {
                // The one place launches are recorded, so Enter and every
                // Ctrl+K action that opens something stay consistent.
                self.mode = Mode::Search;
                self.record_launch();
                UiOutcome::Hide
            }
            ActionResult::Dismiss => {
                self.mode = Mode::Search;
                UiOutcome::Hide
            }
            ActionResult::Shell(cmd) => {
                self.mode = Mode::Search;
                // Launch history lives here, so clearing it never needs to
                // reach the window.
                // Both are answered here: App owns the history and the
                // hidden set, so neither needs the window.
                if cmd == ShellCommand::ClearHistory {
                    self.clear_history();
                    return UiOutcome::Stay;
                }
                if cmd == ShellCommand::ShowHidden {
                    self.show_hidden();
                    return UiOutcome::Stay;
                }
                if cmd == ShellCommand::ShowSources {
                    self.show_sources();
                    return UiOutcome::Stay;
                }
                if cmd == ShellCommand::ShowManage {
                    self.show_manage();
                    return UiOutcome::Stay;
                }
                UiOutcome::Shell(cmd)
            }
            ActionResult::Refresh => {
                self.reload();
                UiOutcome::Stay
            }
            ActionResult::RequestText { prompt, action_id } => {
                self.mode = Mode::TextInput {
                    prompt,
                    action_id,
                    buffer: TextField::default(),
                };
                UiOutcome::Stay
            }
            ActionResult::RequestForm {
                title,
                action_id,
                fields,
            } => {
                self.mode = Mode::Form {
                    title,
                    action_id,
                    fields: fields
                        .into_iter()
                        .map(|f| FormEntry {
                            value: TextField::new(&f.value),
                            label: f.label,
                        })
                        .collect(),
                    focused: 0,
                };
                UiOutcome::Stay
            }
            ActionResult::RequestArguments => {
                // It did not run: a field it needs is empty. Put the caret
                // there, the way an incomplete form would.
                self.mode = Mode::Search;
                self.args.focus = self.first_missing_arg();
                UiOutcome::Stay
            }
        }
    }

    /// Move focus between form fields, wrapping around.
    pub fn form_move(&mut self, delta: i32) {
        if let Mode::Form {
            fields, focused, ..
        } = &mut self.mode
        {
            if fields.is_empty() {
                return;
            }
            let len = fields.len() as i32;
            *focused = ((*focused as i32 + delta).rem_euclid(len)) as usize;
        }
    }

    /// Commit the form to its plugin action.
    pub fn submit_form(&mut self) -> UiOutcome {
        let (action_id, fields) = match &self.mode {
            Mode::Form {
                action_id, fields, ..
            } => (
                *action_id,
                fields
                    .iter()
                    .map(|f| FormField::new(&f.label, f.value.text().trim()))
                    .collect::<Vec<_>>(),
            ),
            _ => return UiOutcome::Stay,
        };
        let result = self.dispatch(|p, item| p.submit_form(action_id, item, &fields));
        self.apply(result)
    }
}
