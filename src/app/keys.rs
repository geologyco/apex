//! What each key does.

use super::*;

impl App {
    /// Do what `key` does.
    pub fn key(&mut self, key: Key, ctrl: bool, shift: bool) -> UiOutcome {
        // Clipboard and caret keys, in whichever text field has focus.
        let motion = match key {
            Key::Ctrl('q') => return UiOutcome::Shell(ShellCommand::Quit),
            Key::Ctrl('v') => return UiOutcome::Paste,
            Key::Insert if shift => return UiOutcome::Paste,
            Key::Ctrl('c') | Key::Insert => {
                let text = self.selected_text().filter(|_| ctrl);
                return text.map_or(UiOutcome::Stay, UiOutcome::Copy);
            }
            Key::Ctrl('x') => return self.cut().map_or(UiOutcome::Stay, UiOutcome::Copy),
            Key::Delete if shift => return self.cut().map_or(UiOutcome::Stay, UiOutcome::Copy),
            Key::Delete => {
                self.edit(Edit::Delete { word: ctrl });
                return UiOutcome::Stay;
            }
            Key::Ctrl('a') => {
                self.edit(Edit::SelectAll);
                return UiOutcome::Stay;
            }
            Key::Left => Some(Motion::Left),
            Key::Right => Some(Motion::Right),
            Key::Home => Some(Motion::Home),
            Key::End => Some(Motion::End),
            _ => None,
        };
        if let Some(motion) = motion {
            self.edit(Edit::Move {
                motion,
                word: ctrl,
                select: shift,
            });
            return UiOutcome::Stay;
        }

        let page = crate::scene::MAX_VISIBLE_ROWS as i32;
        match (&self.mode, key) {
            // Out of an argument field first, then out of a view; Esc in the
            // query dismisses.
            (Mode::Search, Key::Escape) => {
                if !self.leave_args() && !self.leave_view() {
                    return UiOutcome::Hide;
                }
            }
            // Into the selected row's arguments and between them.
            (Mode::Search, Key::Tab) => {
                self.tab(shift);
            }
            (Mode::Search, Key::Ctrl('k')) => {
                self.open_actions();
            }
            (Mode::Search, Key::Down) => self.move_selection(1),
            (Mode::Search, Key::Up) => self.move_selection(-1),
            (Mode::Search, Key::PageDown) => self.move_selection(page),
            (Mode::Search, Key::PageUp) => self.move_selection(-page),
            (Mode::Search, Key::Enter) => return self.activate_selected(),

            (Mode::Actions { .. }, Key::Ctrl('k')) => self.close_panel(),
            (Mode::Actions { .. }, Key::Down) => self.panel_move(1),
            (Mode::Actions { .. }, Key::Up) => self.panel_move(-1),
            (Mode::Actions { .. }, Key::Enter) => return self.run_panel_action(),

            (Mode::TextInput { .. }, Key::Enter) => return self.submit_text_input(),

            // Tab and the arrows both move between fields; Shift+Tab and
            // Up go back.
            (Mode::Form { .. }, Key::Tab) => self.form_move(if shift { -1 } else { 1 }),
            (Mode::Form { .. }, Key::Down) => self.form_move(1),
            (Mode::Form { .. }, Key::Up) => self.form_move(-1),
            (Mode::Form { .. }, Key::Enter) => return self.submit_form(),

            (_, Key::Escape) => self.close_panel(),
            _ => {}
        }
        UiOutcome::Stay
    }
}
