//! The mouse: hovering, clicking, the wheel and the scrollbar, and which row
//! is where.

use super::*;

impl App {
    /// The pointer is at a client-space point, in DIPs: hover to highlight,
    /// or carry on a scrollbar drag. True if that changed anything.
    ///
    /// Only once it has actually moved: showing the window under a resting
    /// pointer reports it too, which would otherwise yank the selection away
    /// from the top row before the user has touched anything. And not while
    /// an argument is being typed: the fields belong to the selected row, so
    /// a nudge of the mouse would take what was typed with it.
    pub fn pointer_moved(&mut self, x: f32, y: f32) -> bool {
        let before = self.pointer.replace((x, y));
        if self.scroll_drag.is_some() {
            return self.scrollbar_drag(y);
        }
        if before.is_none_or(|p| p == (x, y)) {
            return false;
        }
        match (self.panel_hit(x, y), &mut self.mode) {
            (None, _) if self.args.focus.is_none() => {
                self.row_at(x, y).is_some_and(|row| self.select(row))
            }
            (Some(PanelHit::Row(row)), Mode::Actions { selected, .. }) if *selected != row => {
                *selected = row;
                true
            }
            _ => false,
        }
    }

    /// The button went down. On the scrollbar that grabs the thumb, or jumps
    /// it to the pointer, and starts a drag; everything else waits for
    /// [`Self::pointer_released`]. True if a drag started.
    pub fn pointer_pressed(&mut self, x: f32, y: f32) -> bool {
        if !matches!(self.mode, Mode::Search) || !self.in_scrollbar(x, y) {
            return false;
        }
        self.scrollbar_press(y);
        true
    }

    /// The button came up: open what was clicked, or put the caret there -
    /// with `shift` extending the selection, as in any edit control.
    pub fn pointer_released(&mut self, x: f32, y: f32, shift: bool) -> UiOutcome {
        if self.scrollbar_release() {
            return UiOutcome::Stay;
        }
        let Some(hit) = self.panel_hit(x, y) else {
            if y < crate::scene::INPUT_H {
                if let Some(hit) = self.renderer.as_ref().and_then(|r| {
                    r.hit_test_input(&self.query, self.arg_fields(), self.arg_focus(), x)
                }) {
                    self.place_caret(hit, shift);
                }
                return UiOutcome::Stay;
            }
            let Some(row) = self.row_at(x, y) else {
                return UiOutcome::Stay;
            };
            self.select(row);
            return self.activate_selected();
        };
        let caret = match (&self.renderer, self.panel(), hit) {
            (Some(r), Some(panel), PanelHit::Row(row)) => r.hit_test_form(&panel, row, x),
            _ => None,
        };
        match (hit, &mut self.mode) {
            (PanelHit::Row(row), Mode::Actions { selected, .. }) => {
                *selected = row;
                return self.run_panel_action();
            }
            // Only the actions: a form or a prompt would take what was typed
            // in it along.
            (PanelHit::Outside, Mode::Actions { .. }) => self.close_panel(),
            (
                PanelHit::Row(row),
                Mode::Form {
                    fields, focused, ..
                },
            ) => {
                if let Some(pos) = caret {
                    fields[row].value.set_caret(pos, shift && *focused == row);
                    *focused = row;
                }
            }
            _ => {}
        }
        UiOutcome::Stay
    }

    /// What a point is on while a panel is open; `None` when none is.
    pub(super) fn panel_hit(&self, x: f32, y: f32) -> Option<PanelHit> {
        let panel = self.panel()?;
        Some(crate::scene::hit_test_panel(
            &panel,
            self.content_height(),
            x,
            y,
        ))
    }

    pub(super) fn list_metrics(&self) -> (f32, f32) {
        let (rows, headers) = (self.results.len(), self.sections.len());
        (
            crate::scene::list_viewport_height(rows, headers),
            crate::scene::list_content_height(rows, headers),
        )
    }

    pub(super) fn max_scroll(&self) -> f32 {
        let (view, content) = self.list_metrics();
        (content - view).max(0.0)
    }

    /// Scroll so the selected row sits fully inside the viewport.
    pub(super) fn ensure_visible(&mut self) {
        let (view, _) = self.list_metrics();
        let row_top = crate::scene::row_offset(&self.sections, self.selected);
        let bottom = row_top + crate::scene::ROW_H;
        // A row that begins a section should bring its heading along.
        let top = if self.sections.iter().any(|(s, _)| *s == self.selected) {
            row_top - crate::scene::HEADER_H
        } else {
            row_top
        };
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + view {
            self.scroll = bottom - view;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Scroll by a wheel delta in DIPs. True if anything moved.
    pub fn scroll_by(&mut self, delta: f32) -> bool {
        let before = self.scroll;
        self.scroll = (self.scroll - delta).clamp(0.0, self.max_scroll());
        self.scroll != before
    }

    pub(super) fn scrollbar(&self) -> Option<crate::scene::Scrollbar> {
        crate::scene::scrollbar(self.results.len(), self.sections.len(), self.scroll)
    }

    /// Whether a client point (DIPs) is on the scrollbar: the strip along
    /// the list's right edge, when the list overflows.
    pub fn in_scrollbar(&self, x: f32, y: f32) -> bool {
        let list_top = crate::scene::INPUT_H + 1.0;
        let (view, _) = self.list_metrics();
        x >= crate::scene::WINDOW_WIDTH - crate::scene::SCROLLBAR_HIT_W
            && y >= list_top
            && y <= list_top + view
            && self.scrollbar().is_some()
    }

    /// Mouse down on the scrollbar at `y`: grab the thumb where it is, or,
    /// on the track, jump the thumb under the pointer and grab its middle.
    /// True if the scroll changed.
    pub fn scrollbar_press(&mut self, y: f32) -> bool {
        let Some(sb) = self.scrollbar() else {
            return false;
        };
        let on_thumb = y >= sb.thumb_top && y < sb.thumb_top + sb.thumb_h;
        self.scroll_drag = Some(if on_thumb {
            y - sb.thumb_top
        } else {
            sb.thumb_h / 2.0
        });
        if on_thumb {
            false
        } else {
            self.scrollbar_drag(y)
        }
    }

    /// Pointer at `y` during a drag: keep the grabbed point of the thumb
    /// under it. True if the scroll changed.
    pub fn scrollbar_drag(&mut self, y: f32) -> bool {
        let Some(grab) = self.scroll_drag else {
            return false;
        };
        let Some(sb) = self.scrollbar() else {
            return false;
        };
        let travel = sb.travel();
        if travel <= 0.0 {
            return false;
        }
        let progress = ((y - grab - sb.track_top) / travel).clamp(0.0, 1.0);
        let before = self.scroll;
        self.scroll = progress * self.max_scroll();
        self.scroll != before
    }

    /// End a drag. True if one was in progress.
    pub fn scrollbar_release(&mut self) -> bool {
        self.scroll_drag.take().is_some()
    }

    /// Row under a client-space point, in DIPs. The scrollbar strip is not
    /// a row: a click there scrolls, it never opens what is under it.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let list_top = crate::scene::INPUT_H + 1.0;
        let (view, _) = self.list_metrics();
        // A button that went down in here can come up beside the window.
        let beside = !(0.0..crate::scene::WINDOW_WIDTH).contains(&x);
        if beside || y < list_top || y > list_top + view || self.in_scrollbar(x, y) {
            return None;
        }
        let target = y - list_top + self.scroll;
        (0..self.results.len()).find(|&i| {
            let top = crate::scene::row_offset(&self.sections, i);
            target >= top && target < top + crate::scene::ROW_H
        })
    }

    /// Point the selection at a row, e.g. from a hover. True if it moved.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.results.len() || index == self.selected {
            return false;
        }
        self.selected = index;
        self.sync_args();
        true
    }
}
