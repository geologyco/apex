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

mod field;
mod layout;
mod panel;
mod theme;

use std::borrow::Cow;

use crate::canvas::{Canvas, Error};
use crate::editor::{FormEntry, TextField};
use crate::plugin::{Action, ResultItem};

use field::*;
pub use layout::*;
use panel::draw_panel;
pub use panel::hit_test_panel;
use theme::*;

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
            // blur. A Linux compositor only blurs, and a white page would
            // make a dark window gray, so there the tint covers it twice.
            tint: if cfg!(windows) {
                1.0 - clear
            } else {
                1.0 - clear * clear
            },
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
