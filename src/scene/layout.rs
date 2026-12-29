//! Where everything goes, in logical DIPs. The window is a fixed size, so the
//! list scrolls and nothing ever jumps.

pub const WINDOW_WIDTH: f32 = 680.0;
pub const INPUT_H: f32 = 58.0;
pub const ROW_H: f32 = 44.0;
pub const LIST_PAD: f32 = 6.0;
pub(super) const PAD_X: f32 = 20.0;
pub(super) const SEL_MARGIN: f32 = 8.0;
pub(super) const ICON_SIZE: f32 = 26.0;
pub(super) const ICON_GAP: f32 = 12.0;
pub(super) const BAR_H: f32 = 34.0;
pub const HEADER_H: f32 = 26.0;
// Gap between the title and the dimmed category that follows it.
pub(super) const CATEGORY_GAP: f32 = 8.0;
// Alias pill drawn immediately after a result's title (and category). The
// text is upper-cased and its ink centred in the pill (see `ink_bounds`).
pub(super) const BADGE_H: f32 = 20.0;
pub(super) const BADGE_PAD_X: f32 = 8.0;
pub(super) const BADGE_GAP: f32 = 9.0;
pub(super) const PANEL_W: f32 = 300.0;
pub(super) const PANEL_ROW: f32 = 32.0;
pub(super) const PANEL_PAD: f32 = 6.0;
pub(super) const PANEL_MARGIN: f32 = 8.0;
/// Between the edge of a panel's row and its text.
pub(super) const PANEL_TEXT_X: f32 = 10.0;
/// Width of the text caret.
pub(super) const CARET_W: f32 = 2.0;
// Argument fields: outlined boxes after the query, one per argument the
// selected row takes - Raycast's inline arguments. Each is as wide as its
// name or its value, whichever is longer, up to a share of the bar.
pub(super) const ARG_H: f32 = 32.0;
pub(super) const ARG_PAD_X: f32 = 10.0;
pub(super) const ARG_RADIUS: f32 = 7.0;
/// Between the query and the first field.
pub(super) const ARG_LEAD: f32 = 14.0;
/// Between one field and the next.
pub(super) const ARG_GAP: f32 = 8.0;
/// The widest one field grows; past it, the text scrolls.
pub(super) const ARG_MAX_W: f32 = 260.0;
/// The narrowest the fields squeeze the query, which then scrolls.
pub(super) const ARG_MIN_QUERY_W: f32 = 120.0;
// Scrollbar: a rounded thumb on a faint track at the right edge of the list,
// Raycast-style - shown only when the list overflows.
pub(super) const SCROLLBAR_W: f32 = 6.0;
pub(super) const SCROLLBAR_MARGIN: f32 = 4.0;
pub(super) const SCROLLBAR_PAD: f32 = 4.0;
pub(super) const SCROLLBAR_MIN_THUMB: f32 = 36.0;
/// The thumb's halo, in the opposite polarity to the thumb, so it stays
/// legible whether the backdrop behind it is light or dark.
pub(super) const SCROLLBAR_HALO: f32 = 1.0;
/// Width of the strip along the right edge that counts as the scrollbar for
/// the mouse - wider than the thumb, so it is easy to grab.
pub const SCROLLBAR_HIT_W: f32 = 16.0;

// Forms stack a dim label over an editable value, so they need more width
// than the actions panel - links in particular are long.
pub(super) const FORM_W: f32 = 460.0;
pub(super) const FORM_ROW: f32 = 50.0;
pub(super) const FORM_TITLE_H: f32 = 28.0;
pub(super) const FORM_LABEL_H: f32 = 18.0;

/// Rows the list viewport is tall enough to show at once. The window is a
/// fixed size (see [`content_height`]): the list always occupies this many
/// rows' worth of space, scrolling when there are more and leaving the lower
/// part empty when there are fewer, so the window never jumps around as
/// results come and go.
pub const MAX_VISIBLE_ROWS: usize = 8;

/// The fixed height of the list viewport - always this, regardless of how
/// many rows there are.
pub const LIST_VIEWPORT_H: f32 = LIST_PAD * 2.0 + MAX_VISIBLE_ROWS as f32 * ROW_H;

/// Full height of the list content, headers included. May exceed the
/// viewport, in which case the list scrolls.
pub fn list_content_height(rows: usize, headers: usize) -> f32 {
    LIST_PAD * 2.0 + headers as f32 * HEADER_H + rows as f32 * ROW_H
}

/// Height given to the list on screen: always the fixed viewport.
pub fn list_viewport_height(_rows: usize, _headers: usize) -> f32 {
    LIST_VIEWPORT_H
}

/// Offset of row `index` within the list content.
///
/// A section header occupies `HEADER_H` immediately above the row it starts
/// at, so a row's offset depends on how many headers precede it.
pub fn row_offset<T>(sections: &[(usize, T)], index: usize) -> f32 {
    let headers = sections.iter().filter(|(start, _)| *start <= index).count();
    LIST_PAD + headers as f32 * HEADER_H + index as f32 * ROW_H
}

/// The window's content height. Fixed: input, separator, the full list
/// viewport, and the bottom bar - the same whether the list is full, has one
/// row, or is empty. A fixed window stops the window resizing as you type.
pub fn content_height(_rows: usize, _headers: usize) -> f32 {
    INPUT_H + 1.0 + LIST_VIEWPORT_H + BAR_H
}

/// Where the scrollbar is, in DIPs. Shared by the painter and the mouse
/// hit-testing so a click lands on exactly what is drawn.
pub struct Scrollbar {
    pub x0: f32,
    pub x1: f32,
    pub track_top: f32,
    pub track_h: f32,
    pub thumb_top: f32,
    pub thumb_h: f32,
}

impl Scrollbar {
    /// How far the thumb can move along the track.
    pub fn travel(&self) -> f32 {
        (self.track_h - self.thumb_h).max(0.0)
    }
}

/// The scrollbar for a list of `rows` and `headers` scrolled to `scroll`, or
/// `None` when the list fits and there is no scrollbar.
pub fn scrollbar(rows: usize, headers: usize, scroll: f32) -> Option<Scrollbar> {
    let view_h = list_viewport_height(rows, headers);
    let content_h = list_content_height(rows, headers);
    if content_h <= view_h {
        return None;
    }
    let track_top = INPUT_H + 1.0 + SCROLLBAR_PAD;
    let track_h = view_h - SCROLLBAR_PAD * 2.0;
    let thumb_h = (view_h / content_h * track_h)
        .max(SCROLLBAR_MIN_THUMB)
        .min(track_h);
    let travel = (track_h - thumb_h).max(0.0);
    let progress = (scroll / (content_h - view_h)).clamp(0.0, 1.0);
    let x1 = WINDOW_WIDTH - SCROLLBAR_MARGIN;
    Some(Scrollbar {
        x0: x1 - SCROLLBAR_W,
        x1,
        track_top,
        track_h,
        thumb_top: track_top + travel * progress,
        thumb_h,
    })
}

pub(super) fn form_panel_height(fields: usize) -> f32 {
    FORM_TITLE_H + fields as f32 * FORM_ROW + PANEL_PAD * 2.0
}

/// Window height needed to show a form with `fields` rows without clipping.
///
/// The overlay draws inside the existing window, so a form opened over a
/// short result list would otherwise be cut off at the bottom.
pub fn form_window_height(fields: usize) -> f32 {
    INPUT_H + 1.0 + PANEL_MARGIN * 2.0 + form_panel_height(fields) + BAR_H
}
