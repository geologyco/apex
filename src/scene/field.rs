//! Text fields, and the search bar they line up in.

use super::*;

/// How far a field's content is shifted left so the caret stays in view.
pub(super) fn field_shift(caret_x: f32, avail: f32) -> f32 {
    (caret_x + CARET_W - avail).max(0.0)
}

/// Where the parts of the search bar go, in DIPs.
pub(super) struct InputLayout {
    /// Right edge of the query field, which starts at `PAD_X`.
    pub query_right: f32,
    /// Left and right edge of each argument field.
    pub args: Vec<(f32, f32)>,
}

/// Lay out the search bar: the query, then a field per argument straight
/// after its text. Shared by drawing and hit-testing, so a click lands on
/// exactly what is drawn.
pub(super) fn input_layout(c: &Canvas, query: &TextField, args: &[FormEntry]) -> InputLayout {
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
pub(super) fn hit_test_field(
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
pub(super) struct Focus {
    /// Off during the blink's dark phase.
    pub caret_visible: bool,
    /// Caret extent above and below the field's middle, in DIPs.
    pub caret_half: f32,
}

/// Paint one editable field inside `rect`: selection highlight, text, and -
/// when focused - the caret.
///
/// Text wider than the field scrolls left so the caret stays visible; the
/// field is clipped to its rect so the overflow never shows.
pub(super) fn draw_field(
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

/// The search bar: the query, or its placeholder, then the selected row's
/// argument fields.
pub(super) fn draw_input(c: &mut Canvas, p: &Palette, frame: &Frame, width: f32) {
    let Frame {
        query,
        args,
        arg_focus,
        caret_visible,
        ..
    } = *frame;
    let bar = Rect {
        left: PAD_X,
        top: 0.0,
        right: width - PAD_X,
        bottom: INPUT_H,
    };
    if query.is_empty() && args.is_empty() {
        c.text("Search apps and commands…", Font::Input, &bar, p.dim);
    }
    let layout = input_layout(c, query, args);
    // No caret anywhere while a panel has the keyboard.
    let typing = frame.panel.is_none();
    draw_field(
        c,
        p,
        query,
        Font::Input,
        &Rect {
            right: layout.query_right,
            ..bar
        },
        (typing && arg_focus.is_none()).then_some(Focus {
            caret_visible,
            caret_half: 12.0,
        }),
    );
    for (i, (arg, &(left, right))) in args.iter().zip(&layout.args).enumerate() {
        let focused = typing && arg_focus == Some(i);
        let top = (INPUT_H - ARG_H) / 2.0;
        // Outline inset half a DIP so the hairline stays crisp; the field
        // with the caret is drawn brighter.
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
}
