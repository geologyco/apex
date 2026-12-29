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
mod list;
mod panel;
#[cfg(test)]
mod tests;
mod theme;

use std::borrow::Cow;

use crate::canvas::{Canvas, ENTER, Error};
use crate::editor::{FormEntry, TextField};
use crate::plugin::{Action, ResultItem};

use field::*;
pub use layout::*;
use list::draw_list;
use panel::draw_panel;
pub use panel::{hit_test_panel, panel_band};
use theme::*;

/// A box in logical DIPs.
#[derive(Clone, Copy)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// A slice of the window as wide as it is, in logical DIPs: what of it has
/// changed, so that the rest need not be drawn again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band {
    pub top: f32,
    pub bottom: f32,
}

impl Band {
    /// The whole window, however tall.
    pub const ALL: Band = Band {
        top: 0.0,
        bottom: f32::MAX,
    };

    /// Whether what is between `top` and `bottom` is in it, even in part.
    pub fn has(&self, top: f32, bottom: f32) -> bool {
        top < self.bottom && bottom > self.top
    }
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
        Ok(Self {
            canvas: Canvas::new()?,
            palette: if dark { &DARK } else { &LIGHT },
            translucent,
            tint: crate::canvas::tint(tint.unwrap_or(0.5).clamp(0.0, 1.0)),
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

    /// Draw what of `frame` is in `band` onto the canvas, which has the rest
    /// from before.
    pub fn draw(&mut self, frame: &Frame, place: &Placement, band: Band) {
        let p = self.palette;
        let c = &mut self.canvas;
        // The compositor's live blur shows through wherever the frame is
        // transparent; when there is one, this is the tint over it. A solid
        // fill is not faded: without a backdrop a faded one would show as a
        // darkened slab rather than a fade. The foreground fades in over it.
        let background = Color {
            a: if self.translucent {
                self.tint * place.opacity
            } else {
                1.0
            },
            ..p.background
        };
        if !c.begin(place, band, background) {
            return;
        }
        let width = place.width as f32 * 96.0 / place.dpi;
        let height = place.height as f32 * 96.0 / place.dpi;
        let line = |top| Rect {
            left: 0.0,
            top,
            right: width,
            bottom: top + 1.0,
        };

        // The list region and bottom bar are always drawn - the window is
        // a fixed size, so an empty result set leaves the list area blank
        // rather than collapsing the window to the input.
        let list_top = INPUT_H + 1.0;
        let bar_top = height - BAR_H;
        if band.has(0.0, list_top) {
            draw_input(c, p, frame, width);
            c.fill(&line(INPUT_H), p.faint);
        }
        if band.has(list_top, bar_top) {
            draw_list(c, p, frame, width, band);
        }
        if band.has(bar_top, height) {
            c.fill(&line(bar_top), p.faint);
            let bar = Rect {
                left: PAD_X,
                top: bar_top,
                right: width - PAD_X,
                bottom: height,
            };
            c.text("Apex", Font::SubtitleLeft, &bar, p.dim);
            c.text(&hints(frame), Font::Subtitle, &bar, p.dim);
        }

        // Overlay panel (actions / text input / form), bottom-right. Outside
        // the results block: a form can be taller than a short result list,
        // and the window is sized to fit it.
        if let Some(view) = &frame.panel {
            draw_panel(c, p, view, (width, height), frame.caret_visible, band);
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
            crate::canvas::CORNER,
            p.border,
        );
        c.end();
    }
}

/// The keys that do something, for the bottom bar.
fn hints(frame: &Frame) -> String {
    match frame.panel {
        Some(PanelView::Form { .. }) => format!("Save {ENTER}      Field Tab"),
        Some(PanelView::TextInput { .. }) => format!("Confirm {ENTER}"),
        Some(PanelView::Actions { .. }) => format!("Run {ENTER}"),
        None => format!("{} {ENTER}      Actions Ctrl+K", frame.enter_hint),
    }
}
