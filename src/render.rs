//! The scene: the window's layout and colours, and everything drawn in it. All
//! layout is in logical DIPs.
//!
//! What it is drawn with is [`crate::canvas`], which each system has its own
//! of: Direct2D and DirectWrite on Windows, Cairo and Pango on Linux. The
//! scene is described once, here, so the two look alike.
//!
//! Wherever the frame is transparent, the live blur the compositor puts
//! behind the window shows through - so when translucent, the background is
//! just a tint over it.

use std::borrow::Cow;

use crate::canvas::{Canvas, Error};
use crate::editor::{FormEntry, TextField};
use crate::plugin::{Action, ResultItem};

/// A box in logical DIPs.
#[derive(Clone, Copy)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Straight (not premultiplied) sRGB.
#[derive(Clone, Copy)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// The scene's text styles.
#[derive(Clone, Copy)]
pub enum Font {
    Input,
    Arg,
    Title,
    /// Small text against the right edge.
    Subtitle,
    SubtitleLeft,
    Panel,
    Badge,
    Header,
}

/// How a [`Font`] is set.
pub struct Style {
    /// In DIPs.
    pub size: f32,
    pub semibold: bool,
    /// Centred in the height of its box, rather than from its top.
    pub middle: bool,
    pub right: bool,
    /// Whether text too wide for its box may run on past it: editable fields
    /// scroll sideways instead, to keep the caret in view.
    pub runs_on: bool,
}

impl Font {
    pub const ALL: [Font; 8] = [
        Font::Input,
        Font::Arg,
        Font::Title,
        Font::Subtitle,
        Font::SubtitleLeft,
        Font::Panel,
        Font::Badge,
        Font::Header,
    ];

    pub fn style(self) -> Style {
        let plain = |size| Style {
            size,
            semibold: false,
            middle: true,
            right: false,
            runs_on: false,
        };
        match self {
            Font::Input => Style {
                runs_on: true,
                ..plain(20.0)
            },
            Font::Arg => Style {
                runs_on: true,
                ..plain(15.0)
            },
            Font::Title => plain(15.0),
            Font::Subtitle => Style {
                right: true,
                ..plain(12.0)
            },
            Font::SubtitleLeft => plain(12.0),
            Font::Panel => Style {
                runs_on: true,
                ..plain(14.0)
            },
            // The pill places its text by the measured ink, so it needs a
            // fixed, known origin.
            Font::Badge => Style {
                middle: false,
                ..plain(11.0)
            },
            Font::Header => Style {
                semibold: true,
                ..plain(11.5)
            },
        }
    }
}

/// Side of the (generous) box the ink of a text is measured in; the text is
/// never wrapped or clipped by it.
pub const INK_BOX: f32 = 512.0;

/// Where the glyphs of a text actually are, relative to its origin.
pub struct Ink {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

// ---- layout (logical DIPs) ----
pub const WINDOW_WIDTH: f32 = 680.0;
pub const INPUT_H: f32 = 58.0;
pub const ROW_H: f32 = 44.0;
pub const LIST_PAD: f32 = 6.0;
const PAD_X: f32 = 20.0;
const SEL_MARGIN: f32 = 8.0;
const ICON_SIZE: f32 = 26.0;
const ICON_GAP: f32 = 12.0;
const BAR_H: f32 = 34.0;
pub const HEADER_H: f32 = 26.0;
// Gap between the title and the dimmed category that follows it.
const CATEGORY_GAP: f32 = 8.0;
// Alias pill drawn immediately after a result's title (and category). The
// text is upper-cased and its ink centred in the pill (see `ink_bounds`).
const BADGE_H: f32 = 20.0;
const BADGE_PAD_X: f32 = 8.0;
const BADGE_GAP: f32 = 9.0;
const PANEL_W: f32 = 300.0;
const PANEL_ROW: f32 = 32.0;
const PANEL_PAD: f32 = 6.0;
const PANEL_MARGIN: f32 = 8.0;
/// Between the edge of a panel's row and its text.
const PANEL_TEXT_X: f32 = 10.0;
/// Width of the text caret.
const CARET_W: f32 = 2.0;
// Argument fields: outlined boxes after the query, one per argument the
// selected row takes - Raycast's inline arguments. Each is as wide as its
// name or its value, whichever is longer, up to a share of the bar.
const ARG_H: f32 = 32.0;
const ARG_PAD_X: f32 = 10.0;
const ARG_RADIUS: f32 = 7.0;
/// Between the query and the first field.
const ARG_LEAD: f32 = 14.0;
/// Between one field and the next.
const ARG_GAP: f32 = 8.0;
/// The widest one field grows; past it, the text scrolls.
const ARG_MAX_W: f32 = 260.0;
/// The narrowest the fields squeeze the query, which then scrolls.
const ARG_MIN_QUERY_W: f32 = 120.0;
// Scrollbar: a rounded thumb on a faint track at the right edge of the list,
// Raycast-style - shown only when the list overflows.
const SCROLLBAR_W: f32 = 6.0;
const SCROLLBAR_MARGIN: f32 = 4.0;
const SCROLLBAR_PAD: f32 = 4.0;
const SCROLLBAR_MIN_THUMB: f32 = 36.0;
/// The thumb's halo, in the opposite polarity to the thumb, so it stays
/// legible whether the backdrop behind it is light or dark.
const SCROLLBAR_HALO: f32 = 1.0;
/// Width of the strip along the right edge that counts as the scrollbar for
/// the mouse - wider than the thumb, so it is easy to grab.
pub const SCROLLBAR_HIT_W: f32 = 16.0;

// Forms stack a dim label over an editable value, so they need more width
// than the actions panel - links in particular are long.
const FORM_W: f32 = 460.0;
const FORM_ROW: f32 = 50.0;
const FORM_TITLE_H: f32 = 28.0;
const FORM_LABEL_H: f32 = 18.0;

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

fn form_panel_height(fields: usize) -> f32 {
    FORM_TITLE_H + fields as f32 * FORM_ROW + PANEL_PAD * 2.0
}

/// Window height needed to show a form with `fields` rows without clipping.
///
/// The overlay draws inside the existing window, so a form opened over a
/// short result list would otherwise be cut off at the bottom.
pub fn form_window_height(fields: usize) -> f32 {
    INPUT_H + 1.0 + PANEL_MARGIN * 2.0 + form_panel_height(fields) + BAR_H
}

/// Everything the renderer needs for one frame.
pub struct Frame<'a> {
    pub query: &'a TextField,
    /// The selected row's argument fields, drawn after the query. Empty
    /// when it takes none, or while they are out of sight.
    pub args: &'a [FormEntry],
    /// Which of `args` has the caret; `None` while the query has it.
    pub arg_focus: Option<usize>,
    pub caret_visible: bool,
    pub results: &'a [ResultItem],
    pub selected: usize,
    /// `(first row index, heading)`, ascending. Empty for a typed query.
    pub sections: &'a [(usize, Cow<'static, str>)],
    /// Per row, whether it is drawn dimmed (turned off in the sources
    /// view). Shorter than `results` means the rest are not.
    pub dimmed: &'a [bool],
    /// The verb Enter performs on a row ("Open", or "Toggle" in the sources
    /// view), for the bottom bar.
    pub enter_hint: &'a str,
    /// How far the list is scrolled, in DIPs.
    pub scroll: f32,
    pub panel: Option<PanelView<'a>>,
}

/// Overlay state (actions panel or text input), anchored bottom-right.
pub enum PanelView<'a> {
    Actions {
        actions: &'a [Action],
        selected: usize,
    },
    TextInput {
        prompt: &'a str,
        buffer: &'a TextField,
    },
    Form {
        title: &'a str,
        fields: &'a [FormEntry],
        focused: usize,
    },
}

/// What a click in the search bar lands on, with the byte offset in that
/// field's text nearest to it.
pub enum InputHit {
    Query(usize),
    /// An argument field, by index, and the offset in its value.
    Arg(usize, usize),
}

/// What a point is on while a panel is open.
#[derive(Clone, Copy)]
pub enum PanelHit {
    Outside,
    /// An action, or a form's field, by index.
    Row(usize),
    /// In the panel, but on neither.
    Blank,
}

/// The frame's size on screen, in physical pixels.
pub struct Placement {
    pub width: u32,
    pub height: u32,
    pub dpi: f32,
    /// Opacity of everything drawn, tint included, `0..=1`; the summon
    /// animation ramps it, per pixel.
    pub opacity: f32,
}

// ---- theme ----
const fn rgba(rgb: u32, a: f32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

/// The colours of one appearance. Two exist, following the system's
/// light/dark setting; `[appearance] theme` pins either.
pub struct Palette {
    /// Window background colour. Painted opaque when there is no live blur,
    /// and as a tint at `[appearance] opacity` over the blur otherwise, so
    /// only the RGB matters here.
    background: Color,
    text: Color,
    dim: Color,
    /// Hairline separators.
    faint: Color,
    /// The highlighted row.
    select: Color,
    panel: Color,
    badge_bg: Color,
    badge_fg: Color,
    /// Hairline edge of the alias pill.
    badge_border: Color,
    /// Selected text.
    selection: Color,
    /// Hairline rim just inside the window edge - the "glass edge" that
    /// reads as frosted even over a dark backdrop, where the blur alone is
    /// invisible.
    border: Color,
    /// The scrollbar thumb, its faint track, and the thumb's halo (opposite
    /// polarity, so the thumb reads over a light or a dark backdrop).
    scrollbar: Color,
    scrollbar_track: Color,
    scrollbar_halo: Color,
}

// Over a dark desktop a dark tint on a dark blur is just dark, so the rim
// below is what keeps the window reading as glass rather than a solid slab.
const DARK: Palette = Palette {
    background: rgba(0x121216, 0.50),
    text: rgba(0xF4F4F6, 1.0),
    dim: rgba(0xF4F4F6, 0.42),
    faint: rgba(0xFFFFFF, 0.08),
    select: rgba(0xFFFFFF, 0.10),
    panel: rgba(0x26262B, 0.94),
    badge_bg: rgba(0xFFFFFF, 0.13),
    badge_fg: rgba(0xF4F4F6, 0.65),
    badge_border: rgba(0xFFFFFF, 0.16),
    selection: rgba(0x4C8DFF, 0.45),
    border: rgba(0xFFFFFF, 0.12),
    scrollbar: rgba(0xFFFFFF, 0.50),
    scrollbar_track: rgba(0xFFFFFF, 0.06),
    scrollbar_halo: rgba(0x000000, 0.22),
};

const LIGHT: Palette = Palette {
    background: rgba(0xF6F6F8, 0.55),
    text: rgba(0x1B1B1F, 1.0),
    dim: rgba(0x1B1B1F, 0.50),
    faint: rgba(0x000000, 0.09),
    // A gray of its own rather than a faint black, which was lost over white.
    select: rgba(0x9A9AA2, 0.70),
    panel: rgba(0xF0F0F3, 0.96),
    badge_bg: rgba(0x000000, 0.09),
    badge_fg: rgba(0x1B1B1F, 0.70),
    badge_border: rgba(0x000000, 0.14),
    selection: rgba(0x3B82F6, 0.35),
    border: rgba(0x000000, 0.14),
    scrollbar: rgba(0x000000, 0.42),
    scrollbar_track: rgba(0x000000, 0.06),
    scrollbar_halo: rgba(0xFFFFFF, 0.30),
};

/// The window's rounded corners, which the rim just inside its edge follows.
/// Windows cuts them itself, at 8.
const CORNER: f32 = if cfg!(windows) { 8.0 } else { 11.5 };

/// The Enter key in the bottom bar. Few Linux fonts have the arrow, and
/// loading one that does costs more than all the other text together, so
/// there it is a word, set off by a second space.
const ENTER: &str = if cfg!(windows) { "\u{21b5}" } else { " Enter" };

pub struct Renderer {
    pub canvas: Canvas,
    palette: &'static Palette,
    /// Whether the compositor is providing a live blur behind the window.
    /// When true the background is a tint over it; when false, solid.
    translucent: bool,
    /// Alpha of that tint, `[appearance] opacity`.
    tint: f32,
}

impl Renderer {
    /// `translucent` means the compositor is blurring behind the window, so
    /// the background is painted as a tint at `tint` (`[appearance]
    /// opacity`, default 0.5) over it; otherwise it is painted solid. `dark`
    /// picks the palette.
    pub fn new(translucent: bool, dark: bool, tint: Option<f32>) -> Result<Self, Error> {
        let clear = 1.0 - tint.unwrap_or(0.5).clamp(0.0, 1.0);
        Ok(Self {
            canvas: Canvas::new()?,
            palette: if dark { &DARK } else { &LIGHT },
            translucent,
            // Windows puts a material of the theme's own colour behind the
            // blur. A Linux compositor only blurs, and a dark desktop would
            // make a light window gray, so there the tint covers it twice.
            tint: if cfg!(windows) || dark { 1.0 - clear } else { 1.0 - clear * clear },
        })
    }

    /// The search bar field under a click at `x` DIPs from the window's left
    /// edge, and the byte offset in it nearest to the click, for placing the
    /// caret with the mouse. `args` and `arg_focus` are the frame's, so this
    /// tests against the layout that was drawn.
    pub fn hit_test_input(
        &self,
        query: &TextField,
        args: &[FormEntry],
        arg_focus: Option<usize>,
        x: f32,
    ) -> Option<InputHit> {
        let c = &self.canvas;
        let layout = input_layout(c, query, args);
        for (i, &(left, right)) in layout.args.iter().enumerate() {
            if (left..right).contains(&x) {
                let pos = hit_test_field(
                    c,
                    Font::Arg,
                    &args[i].value,
                    left + ARG_PAD_X,
                    right - left - ARG_PAD_X * 2.0,
                    arg_focus == Some(i),
                    x,
                )?;
                return Some(InputHit::Arg(i, pos));
            }
        }
        let pos = hit_test_field(
            c,
            Font::Input,
            query,
            PAD_X,
            layout.query_right - PAD_X,
            arg_focus.is_none(),
            x,
        )?;
        Some(InputHit::Query(pos))
    }

    /// The byte offset in form field `index` nearest to a click at `x`.
    pub fn hit_test_form(&self, panel: &PanelView, index: usize, x: f32) -> Option<usize> {
        let PanelView::Form {
            fields, focused, ..
        } = panel
        else {
            return None;
        };
        hit_test_field(
            &self.canvas,
            Font::Panel,
            &fields.get(index)?.value,
            WINDOW_WIDTH - PANEL_MARGIN - FORM_W + PANEL_PAD + PANEL_TEXT_X,
            FORM_W - (PANEL_PAD + PANEL_TEXT_X) * 2.0,
            *focused == index,
            x,
        )
    }

    /// Draw `frame` onto the canvas.
    pub fn draw(&mut self, frame: &Frame, place: &Placement) {
        let Frame {
            query,
            args,
            arg_focus,
            caret_visible,
            results,
            selected,
            sections,
            dimmed,
            enter_hint,
            scroll,
            panel,
        } = frame;
        let (caret_visible, selected, scroll) = (*caret_visible, *selected, *scroll);
        let arg_focus = *arg_focus;
        let p = self.palette;
        let c = &mut self.canvas;
        if !c.begin(place) {
            return;
        }
        let width = place.width as f32 * 96.0 / place.dpi;
        let height = place.height as f32 * 96.0 / place.dpi;
        let full = Rect {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };

        // The compositor's live blur shows through wherever the frame is
        // transparent; when there is one, this is the tint over it. A solid
        // fill is not faded: without a backdrop a faded one would show as a
        // darkened slab rather than a fade. The foreground fades in over it.
        let background = Color {
            a: if self.translucent { self.tint } else { 1.0 },
            ..p.background
        };
        c.opacity = if self.translucent { place.opacity } else { 1.0 };
        if cfg!(windows) {
            c.fill(&full, background);
        } else {
            c.fill_round(&full, CORNER + 0.5, background);
        }
        c.opacity = place.opacity;

        // Search input: the query (or its placeholder), then the
        // selected row's argument fields.
        let input_rect = Rect {
            left: PAD_X,
            top: 0.0,
            right: width - PAD_X,
            bottom: INPUT_H,
        };
        if query.is_empty() && args.is_empty() {
            c.text("Search apps and commands…", Font::Input, &input_rect, p.dim);
        }
        let layout = input_layout(c, query, args);
        // No caret anywhere while a panel has the keyboard.
        let typing = panel.is_none();
        draw_field(
            c,
            p,
            query,
            Font::Input,
            &Rect {
                right: layout.query_right,
                ..input_rect
            },
            (typing && arg_focus.is_none()).then_some(Focus {
                caret_visible,
                caret_half: 12.0,
            }),
        );
        for (i, (arg, &(left, right))) in args.iter().zip(&layout.args).enumerate() {
            let focused = typing && arg_focus == Some(i);
            let top = (INPUT_H - ARG_H) / 2.0;
            // Outline inset half a DIP so the hairline stays crisp; the
            // field with the caret is drawn brighter.
            c.stroke_round(
                &Rect {
                    left: left + 0.5,
                    top: top + 0.5,
                    right: right - 0.5,
                    bottom: top + ARG_H - 0.5,
                },
                ARG_RADIUS,
                if focused { p.dim } else { p.badge_border },
            );
            let inner = Rect {
                left: left + ARG_PAD_X,
                top,
                right: right - ARG_PAD_X,
                bottom: top + ARG_H,
            };
            // The argument's name stands in until something is typed.
            if arg.value.is_empty() {
                c.clip(&inner);
                c.text(&arg.label, Font::Arg, &inner, p.dim);
                c.unclip();
            }
            draw_field(
                c,
                p,
                &arg.value,
                Font::Arg,
                &inner,
                focused.then_some(Focus {
                    caret_visible,
                    caret_half: 9.0,
                }),
            );
        }

        // The list region and bottom bar are always drawn - the window is
        // a fixed size, so an empty result set leaves the list area blank
        // rather than collapsing the window to the input.
        c.fill(
            &Rect {
                left: 0.0,
                top: INPUT_H,
                right: width,
                bottom: INPUT_H + 1.0,
            },
            p.faint,
        );

        let list_top = INPUT_H + 1.0;
        let view_h = list_viewport_height(results.len(), sections.len());
        let list = Rect {
            left: 0.0,
            top: list_top,
            right: width,
            bottom: list_top + view_h,
        };
        // Clip so scrolled rows cannot bleed over the input or bar.
        c.clip(&list);

        for (start, title) in sections.iter() {
            // A header sits directly above the row it introduces.
            let hy = list_top + row_offset(sections, *start) - HEADER_H - scroll;
            if hy + HEADER_H < list_top || hy > list_top + view_h {
                continue;
            }
            c.text(
                title.as_ref(),
                Font::Header,
                &Rect {
                    left: PAD_X,
                    top: hy,
                    right: width - PAD_X,
                    bottom: hy + HEADER_H,
                },
                p.dim,
            );
        }

        for (i, item) in results.iter().enumerate() {
            let y = list_top + row_offset(sections, i) - scroll;
            // Cull rows outside the viewport: the default list can
            // hold every installed app.
            if y + ROW_H < list_top || y > list_top + view_h {
                continue;
            }
            if i == selected {
                c.fill_round(
                    &Rect {
                        left: SEL_MARGIN,
                        top: y,
                        right: width - SEL_MARGIN,
                        bottom: y + ROW_H,
                    },
                    8.0,
                    p.select,
                );
            }
            // A row turned off in the sources view is drawn faded.
            let off = dimmed.get(i).copied().unwrap_or(false);
            if let Some(icon) = &item.icon {
                let top = y + (ROW_H - ICON_SIZE) / 2.0;
                c.image(
                    icon,
                    &Rect {
                        left: PAD_X,
                        top,
                        right: PAD_X + ICON_SIZE,
                        bottom: top + ICON_SIZE,
                    },
                    if off { 0.35 } else { 1.0 },
                );
            }

            // The type column on the right, and what follows the title,
            // measured first: a long title gives way to them.
            let row = Rect {
                left: PAD_X,
                top: y,
                right: width - PAD_X,
                bottom: y + ROW_H,
            };
            let mut taken = 0.0;
            if !item.subtitle.is_empty() {
                c.text(&item.subtitle, Font::Subtitle, &row, p.dim);
                taken += c.measure(&item.subtitle, Font::Subtitle) + BADGE_GAP;
            }
            let category_w = c.measure(&item.category, Font::Title);
            if !item.category.is_empty() {
                taken += CATEGORY_GAP + category_w;
            }
            let badge = item.badge.as_ref().and_then(|badge| {
                let text = badge.to_uppercase();
                let ink = c.ink(&text, Font::Badge)?;
                taken += BADGE_GAP + ink.width + BADGE_PAD_X * 2.0;
                Some((text, ink))
            });

            // Walk a cursor along the row: title, then the dimmed
            // category, then the alias pill - the Raycast order.
            let mut cursor = PAD_X + ICON_SIZE + ICON_GAP;
            let title_right = (row.right - taken).max(cursor);
            c.text(
                &item.title,
                Font::Title,
                &Rect {
                    left: cursor,
                    right: title_right,
                    ..row
                },
                if off { p.dim } else { p.text },
            );
            cursor += c
                .measure(&item.title, Font::Title)
                .min(title_right - cursor);

            // Category, in the same face as the title but dimmed.
            if !item.category.is_empty() {
                cursor += CATEGORY_GAP;
                c.text(
                    &item.category,
                    Font::Title,
                    &Rect {
                        left: cursor,
                        ..row
                    },
                    p.dim,
                );
                cursor += category_w;
            }

            // Alias pill, after the title (and category): the alias
            // in capitals, its ink centred both ways. Centring the
            // ink rather than the font's line box is what keeps
            // capitals (no descenders) from floating high.
            if let Some((text, ink)) = badge {
                let left = cursor + BADGE_GAP;
                let pill = Rect {
                    left,
                    top: y + (ROW_H - BADGE_H) / 2.0,
                    right: left + ink.width + BADGE_PAD_X * 2.0,
                    bottom: y + (ROW_H + BADGE_H) / 2.0,
                };
                c.fill_round(&pill, 6.0, p.badge_bg);
                // Hairline edge, inset half a DIP so the stroke
                // stays crisp - the key-cap look.
                c.stroke_round(
                    &Rect {
                        left: pill.left + 0.5,
                        top: pill.top + 0.5,
                        right: pill.right - 0.5,
                        bottom: pill.bottom - 0.5,
                    },
                    5.5,
                    p.badge_border,
                );
                // Origin such that the ink box lands in the middle of
                // the pill. The box is generous, so nothing wraps in it.
                let origin_x = pill.left + BADGE_PAD_X - ink.left;
                let origin_y = (pill.top + pill.bottom - ink.height) / 2.0 - ink.top;
                c.text(
                    &text,
                    Font::Badge,
                    &Rect {
                        left: origin_x,
                        top: origin_y,
                        right: origin_x + INK_BOX,
                        bottom: origin_y + INK_BOX,
                    },
                    p.badge_fg,
                );
            }
        }
        c.unclip();

        // Scrollbar, when the list is taller than the viewport. A
        // thin rounded thumb on the right edge, sized and positioned
        // by how far through the content the scroll is - Raycast-style.
        if let Some(sb) = scrollbar(results.len(), sections.len(), scroll) {
            let r = SCROLLBAR_W / 2.0;
            // Faint track the whole viewport tall: the gutter reads
            // as one even when the thumb is small.
            c.fill_round(
                &Rect {
                    left: sb.x0,
                    top: sb.track_top,
                    right: sb.x1,
                    bottom: sb.track_top + sb.track_h,
                },
                r,
                p.scrollbar_track,
            );
            let thumb = Rect {
                left: sb.x0,
                top: sb.thumb_top,
                right: sb.x1,
                bottom: sb.thumb_top + sb.thumb_h,
            };
            c.fill_round(
                &Rect {
                    left: thumb.left - SCROLLBAR_HALO,
                    top: thumb.top - SCROLLBAR_HALO,
                    right: thumb.right + SCROLLBAR_HALO,
                    bottom: thumb.bottom + SCROLLBAR_HALO,
                },
                r + SCROLLBAR_HALO,
                p.scrollbar_halo,
            );
            c.fill_round(&thumb, r, p.scrollbar);
        }

        // Bottom bar with key hints.
        let hint = match panel {
            Some(PanelView::Form { .. }) => format!("Save {ENTER}      Field Tab"),
            Some(PanelView::TextInput { .. }) => format!("Confirm {ENTER}"),
            Some(PanelView::Actions { .. }) => format!("Run {ENTER}"),
            None => format!("{enter_hint} {ENTER}      Actions Ctrl+K"),
        };
        let bar_top = height - BAR_H;
        c.fill(
            &Rect {
                left: 0.0,
                top: bar_top,
                right: width,
                bottom: bar_top + 1.0,
            },
            p.faint,
        );
        let bar_rect = Rect {
            left: PAD_X,
            top: bar_top,
            right: width - PAD_X,
            bottom: height,
        };
        c.text("Apex", Font::SubtitleLeft, &bar_rect, p.dim);
        c.text(&hint, Font::Subtitle, &bar_rect, p.dim);

        // Overlay panel (actions / text input / form), bottom-right.
        // Outside the results block: a form can be taller than a short
        // result list, and the window is sized to fit it.
        if let Some(view) = panel {
            draw_panel(c, p, view, (width, height), caret_visible);
        }

        // Glass-edge rim, drawn last so it sits crisply at the very edge
        // over everything. Inset half the stroke so the 1px line stays
        // inside the window and traces its rounded corners.
        c.stroke_round(
            &Rect {
                left: 0.5,
                top: 0.5,
                right: width - 0.5,
                bottom: height - 0.5,
            },
            CORNER,
            p.border,
        );
        c.end();
    }
}

/// The box of an open panel, which sits in the window's bottom right corner.
fn panel_rect(view: &PanelView, width: f32, height: f32) -> Rect {
    let (panel_w, panel_h) = match view {
        PanelView::Actions { actions, .. } => (
            PANEL_W,
            actions.len().max(1) as f32 * PANEL_ROW + PANEL_PAD * 2.0,
        ),
        PanelView::TextInput { .. } => (PANEL_W, PANEL_ROW + PANEL_PAD * 2.0),
        PanelView::Form { fields, .. } => (FORM_W, form_panel_height(fields.len())),
    };
    Rect {
        left: width - PANEL_MARGIN - panel_w,
        top: height - BAR_H - PANEL_MARGIN - panel_h,
        right: width - PANEL_MARGIN,
        bottom: height - BAR_H - PANEL_MARGIN,
    }
}

/// The box of an action, or of a form's field, in the panel at `panel`.
fn panel_row(view: &PanelView, panel: &Rect, index: usize) -> Rect {
    let (first, row_h) = match view {
        PanelView::Form { .. } => (FORM_TITLE_H, FORM_ROW),
        _ => (0.0, PANEL_ROW),
    };
    let top = panel.top + PANEL_PAD + first + index as f32 * row_h;
    Rect {
        left: panel.left + PANEL_PAD,
        top,
        right: panel.right - PANEL_PAD,
        bottom: top + row_h,
    }
}

/// What of an open panel is under a point. `height` is the window's.
pub fn hit_test_panel(view: &PanelView, height: f32, x: f32, y: f32) -> PanelHit {
    let panel = panel_rect(view, WINDOW_WIDTH, height);
    let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    if !inside(&panel) {
        return PanelHit::Outside;
    }
    let rows = match view {
        PanelView::Actions { actions, .. } => actions.len(),
        PanelView::Form { fields, .. } => fields.len(),
        PanelView::TextInput { .. } => 0,
    };
    (0..rows)
        .find(|&i| inside(&panel_row(view, &panel, i)))
        .map_or(PanelHit::Blank, PanelHit::Row)
}

fn draw_panel(
    c: &mut Canvas,
    p: &Palette,
    view: &PanelView,
    (width, height): (f32, f32),
    caret_visible: bool,
) {
    let rect = panel_rect(view, width, height);
    c.fill_round(&rect, 10.0, p.panel);

    match view {
        PanelView::Actions { actions, selected } => {
            for (i, action) in actions.iter().enumerate() {
                let row = panel_row(view, &rect, i);
                if i == *selected {
                    c.fill_round(&row, 6.0, p.select);
                }
                let label_rect = Rect {
                    left: row.left + PANEL_TEXT_X,
                    right: row.right - PANEL_TEXT_X,
                    ..row
                };
                c.text(&action.label, Font::Panel, &label_rect, p.text);
            }
        }
        PanelView::TextInput { prompt, buffer } => {
            let row = panel_row(view, &rect, 0);
            let row = Rect {
                left: row.left + PANEL_TEXT_X,
                right: row.right - PANEL_TEXT_X,
                ..row
            };
            let prompt_text = format!("{prompt}: ");
            c.text(&prompt_text, Font::Panel, &row, p.dim);
            let prompt_w = c.measure(&prompt_text, Font::Panel);
            draw_field(
                c,
                p,
                buffer,
                Font::Panel,
                &Rect {
                    left: row.left + prompt_w + 8.0,
                    ..row
                },
                Some(Focus {
                    caret_visible,
                    caret_half: 9.0,
                }),
            );
        }
        PanelView::Form {
            title,
            fields,
            focused,
        } => {
            let title_rect = Rect {
                left: rect.left + PANEL_PAD + PANEL_TEXT_X,
                top: rect.top + PANEL_PAD,
                right: rect.right - PANEL_PAD - PANEL_TEXT_X,
                bottom: rect.top + PANEL_PAD + FORM_TITLE_H,
            };
            c.text(title, Font::Panel, &title_rect, p.dim);

            for (i, field) in fields.iter().enumerate() {
                let row = panel_row(view, &rect, i);
                if i == *focused {
                    c.fill_round(&row, 6.0, p.select);
                }
                let label_rect = Rect {
                    left: row.left + PANEL_TEXT_X,
                    top: row.top + 3.0,
                    right: row.right - PANEL_TEXT_X,
                    bottom: row.top + 3.0 + FORM_LABEL_H,
                };
                c.text(&field.label, Font::SubtitleLeft, &label_rect, p.dim);

                let value_rect = Rect {
                    left: row.left + PANEL_TEXT_X,
                    top: row.top + FORM_LABEL_H,
                    right: row.right - PANEL_TEXT_X,
                    bottom: row.bottom,
                };
                draw_field(
                    c,
                    p,
                    &field.value,
                    Font::Panel,
                    &value_rect,
                    (i == *focused).then_some(Focus {
                        caret_visible,
                        caret_half: 8.0,
                    }),
                );
            }
        }
    }
}

/// How far a field's content is shifted left so the caret stays in view.
fn field_shift(caret_x: f32, avail: f32) -> f32 {
    (caret_x + CARET_W - avail).max(0.0)
}

/// Where the parts of the search bar go, in DIPs.
struct InputLayout {
    /// Right edge of the query field, which starts at `PAD_X`.
    query_right: f32,
    /// Left and right edge of each argument field.
    args: Vec<(f32, f32)>,
}

/// Lay out the search bar: the query, then a field per argument straight
/// after its text. Shared by drawing and hit-testing, so a click lands on
/// exactly what is drawn.
fn input_layout(c: &Canvas, query: &TextField, args: &[FormEntry]) -> InputLayout {
    let right = WINDOW_WIDTH - PAD_X;
    if args.is_empty() {
        return InputLayout {
            query_right: right,
            args: Vec::new(),
        };
    }
    // Room for the caret just past the text, as `draw_field` places it.
    let caret_room = CARET_W + 1.0;
    let n = args.len() as f32;
    let room = right - PAD_X - ARG_MIN_QUERY_W - ARG_LEAD - ARG_GAP * (n - 1.0);
    let cap = (room / n).min(ARG_MAX_W);
    let widths: Vec<f32> = args
        .iter()
        .map(|a| {
            let name = c.measure(&a.label, Font::Arg);
            let value = c.measure(a.value.text(), Font::Arg);
            (name.max(value) + caret_room + ARG_PAD_X * 2.0).min(cap)
        })
        .collect();
    let fields_w = widths.iter().sum::<f32>() + ARG_GAP * (n - 1.0);
    let wanted = PAD_X + c.measure(query.text(), Font::Input) + caret_room;
    let query_right = wanted.min(right - fields_w - ARG_LEAD);
    let mut x = query_right + ARG_LEAD;
    let spans = widths
        .into_iter()
        .map(|w| {
            let span = (x, x + w);
            x += w + ARG_GAP;
            span
        })
        .collect();
    InputLayout {
        query_right,
        args: spans,
    }
}

/// The byte offset in `field` nearest to `x`, for a field that
/// [`draw_field`] drew from `left` in `avail` DIPs of width - shifted to
/// keep the caret in view only while `focused`, as it was drawn.
fn hit_test_field(
    c: &Canvas,
    font: Font,
    field: &TextField,
    left: f32,
    avail: f32,
    focused: bool,
    x: f32,
) -> Option<usize> {
    let text = field.text();
    let shift = if focused {
        field_shift(c.measure(&text[..field.caret()], font), avail)
    } else {
        0.0
    };
    c.hit(text, font, x - left + shift)
}

/// How a focused field shows its caret. `None` means the field is not the
/// one being edited: no caret, no selection, no scrolling.
#[derive(Clone, Copy)]
struct Focus {
    /// Off during the blink's dark phase.
    caret_visible: bool,
    /// Caret extent above and below the field's middle, in DIPs.
    caret_half: f32,
}

/// Paint one editable field inside `rect`: selection highlight, text, and -
/// when focused - the caret.
///
/// Text wider than the field scrolls left so the caret stays visible; the
/// field is clipped to its rect so the overflow never shows.
fn draw_field(
    c: &mut Canvas,
    p: &Palette,
    field: &TextField,
    font: Font,
    rect: &Rect,
    focus: Option<Focus>,
) {
    let text = field.text();
    let caret_x = c.measure(&text[..field.caret()], font);
    let shift = if focus.is_some() {
        field_shift(caret_x, rect.right - rect.left)
    } else {
        0.0
    };
    let left = rect.left - shift;
    let mid = (rect.top + rect.bottom) / 2.0;
    c.clip(rect);
    if let Some(focus) = focus
        && let Some((a, b)) = field.selection()
    {
        let x0 = left + c.measure(&text[..a], font);
        let x1 = left + c.measure(&text[..b], font);
        c.fill_round(
            &Rect {
                left: x0,
                top: mid - focus.caret_half - 1.0,
                right: x1,
                bottom: mid + focus.caret_half + 1.0,
            },
            3.0,
            p.selection,
        );
    }
    c.text(
        text,
        font,
        &Rect {
            left,
            // No wrapping, so the right edge only needs to be far away.
            right: left + 1.0e5,
            ..*rect
        },
        p.text,
    );
    if let Some(focus) = focus
        && focus.caret_visible
    {
        let cx = left + caret_x + 1.0;
        c.fill(
            &Rect {
                left: cx,
                top: mid - focus.caret_half,
                right: cx + CARET_W,
                bottom: mid + focus.caret_half,
            },
            p.text,
        );
    }
    c.unclip();
}
