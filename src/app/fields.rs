//! Text editing: the query, and the selected row's argument fields after it.

use super::*;

impl App {
    /// The field keyboard input currently goes to: in search mode the query
    /// or the argument field with the caret, else the prompt's buffer or
    /// the focused form field. None while the actions panel is up.
    pub(super) fn focused_field(&mut self) -> Option<&mut TextField> {
        match &mut self.mode {
            Mode::Search => match self.args.focus {
                Some(i) => self.args.fields.get_mut(i).map(|f| &mut f.value),
                None => Some(&mut self.query),
            },
            Mode::TextInput { buffer, .. } => Some(buffer),
            Mode::Form {
                fields, focused, ..
            } => fields.get_mut(*focused).map(|f| &mut f.value),
            Mode::Actions { .. } => None,
        }
    }

    /// Whether typing goes to the query, and so re-runs the search.
    pub(super) fn query_focused(&self) -> bool {
        matches!(self.mode, Mode::Search) && self.args.focus.is_none()
    }

    /// Apply an edit to the focused field. Returns whether its text changed;
    /// a changed query is re-run against the plugins here, so callers only
    /// need to repaint (and refit the window).
    pub fn edit(&mut self, edit: Edit) -> bool {
        if matches!(self.mode, Mode::Search) && self.cross_fields(&edit) {
            return false;
        }
        let in_query = self.query_focused();
        if in_query && self.query.is_empty() && matches!(edit, Edit::Backspace { .. }) {
            return self.leave_view();
        }
        let Some(field) = self.focused_field() else {
            return false;
        };
        let changed = field.apply(edit);
        if changed && in_query {
            self.refresh_results();
        }
        changed
    }

    /// Keys that move the caret between the query and the argument fields
    /// rather than editing either. True if `edit` was one of them:
    ///
    /// - Space straight after the selected row's alias jumps into its first
    ///   argument, as in Raycast - or into the view it opens.
    /// - Backspace in an empty argument steps back to the field before it.
    /// - Left and Right carry on into the next field from either end of
    ///   one. With Shift they only ever select.
    pub(super) fn cross_fields(&mut self, edit: &Edit) -> bool {
        let count = self.args.fields.len();
        if count == 0 {
            let query = &self.query;
            let at_end = query.selection().is_none() && query.caret() == query.text().len();
            return matches!(edit, Edit::Char(0x20))
                && at_end
                && self.alias_typed()
                && self.open_view();
        }
        let focus = self.args.focus;
        let field = match focus {
            Some(i) => &self.args.fields[i].value,
            None => &self.query,
        };
        let collapsed = field.selection().is_none();
        let at_start = collapsed && field.caret() == 0;
        let at_end = collapsed && field.caret() == field.text().len();
        let empty = field.is_empty();
        // The neighbouring fields; the query comes before the first argument.
        let next = focus.map_or(0, |i| i + 1);
        let back = focus.and_then(|i| i.checked_sub(1));
        let in_query = focus.is_none();
        let (to, at_end_of_target) = match edit {
            Edit::Char(0x20) if in_query && at_end && self.alias_typed() => (Some(0), false),
            Edit::Backspace { .. } if !in_query && empty => (back, true),
            Edit::Move {
                motion: Motion::Right,
                select: false,
                ..
            } if at_end && next < count => (Some(next), false),
            Edit::Move {
                motion: Motion::Left,
                select: false,
                ..
            } if at_start && !in_query => (back, true),
            _ => return false,
        };
        self.args.focus = to;
        let target = match to {
            Some(i) => &mut self.args.fields[i].value,
            None => &mut self.query,
        };
        let pos = if at_end_of_target {
            target.text().len()
        } else {
            0
        };
        target.set_caret(pos, false);
        true
    }

    /// Whether the query is exactly the selected row's alias.
    pub(super) fn alias_typed(&self) -> bool {
        self.results
            .get(self.selected)
            .and_then(|item| item.badge.as_deref())
            .is_some_and(|alias| alias.eq_ignore_ascii_case(self.query.text()))
    }

    /// Tab, or Shift+Tab with `back`: move the caret from the query into the
    /// selected row's argument fields and on through them, stopping at
    /// either end. False when the row takes no arguments.
    pub fn tab(&mut self, back: bool) -> bool {
        let count = self.args.fields.len();
        if count == 0 || !matches!(self.mode, Mode::Search) {
            return false;
        }
        self.args.focus = match (self.args.focus, back) {
            (None, false) => Some(0),
            (Some(i), false) => Some((i + 1).min(count - 1)),
            (None, true) | (Some(0), true) => None,
            (Some(i), true) => Some(i - 1),
        };
        true
    }

    /// Esc while typing an argument: back to the query, keeping what was
    /// typed. False when the query had the caret already, so that Esc goes
    /// on to dismiss apex.
    pub fn leave_args(&mut self) -> bool {
        self.args.focus.take().is_some()
    }

    /// The argument fields to draw after the query. Kept out of sight on an
    /// empty query until they are used, so browsing the default list keeps
    /// its placeholder instead of flashing fields for every row that takes
    /// arguments.
    pub fn arg_fields(&self) -> &[FormEntry] {
        let a = &self.args;
        let used = a.focus.is_some() || a.fields.iter().any(|f| !f.value.is_empty());
        if self.query.is_empty() && !used {
            &[]
        } else {
            &a.fields
        }
    }

    /// Which argument field has the caret, if one does.
    pub fn arg_focus(&self) -> Option<usize> {
        self.args.focus
    }

    /// What has been typed into each argument field, trimmed like prompts
    /// and forms are.
    pub(super) fn arg_values(&self) -> Vec<String> {
        self.args
            .fields
            .iter()
            .map(|f| f.value.text().trim().to_string())
            .collect()
    }

    /// The first required argument left empty, or failing that the first
    /// argument.
    pub(super) fn first_missing_arg(&self) -> Option<usize> {
        let a = &self.args;
        a.specs
            .iter()
            .zip(&a.fields)
            .position(|(spec, f)| spec.required && f.value.text().trim().is_empty())
            .or((!a.fields.is_empty()).then_some(0))
    }

    /// Selected text of the focused field, for Ctrl+C.
    pub fn selected_text(&mut self) -> Option<String> {
        self.focused_field()?.selected_text().map(str::to_string)
    }

    /// Remove and return the focused field's selection, for Ctrl+X.
    pub fn cut(&mut self) -> Option<String> {
        let in_query = self.query_focused();
        let text = self.focused_field()?.cut()?;
        if in_query {
            self.refresh_results();
        }
        Some(text)
    }

    /// Put the caret where the search bar was clicked: in the query, or in
    /// an argument field, which takes the focus. `select` extends the
    /// selection, but only within the field that already had the caret.
    pub fn place_caret(&mut self, hit: InputHit, select: bool) {
        let (to, pos) = match hit {
            InputHit::Query(pos) => (None, pos),
            InputHit::Arg(i, pos) if i < self.args.fields.len() => (Some(i), pos),
            InputHit::Arg(..) => return,
        };
        let select = select && to == self.args.focus;
        self.args.focus = to;
        let field = match to {
            Some(i) => &mut self.args.fields[i].value,
            None => &mut self.query,
        };
        field.set_caret(pos, select);
    }

    /// Reset for the next summon: search mode, empty query, and the default
    /// list. The review listings (Hidden, Sources, Manage) are entered by a
    /// command and must not come back on their own - in the sources view
    /// Enter writes config rather than launching, so a launcher that
    /// reopened there would turn a habitual Enter into a silent toggle.
    pub fn clear_query(&mut self) {
        self.mode = Mode::Search;
        self.actions_return = None;
        self.leave_listing();
        // Typed arguments go too, even if the same row comes back on top.
        self.args = ArgInput::default();
        self.query.clear();
        self.refresh_results();
    }
}
