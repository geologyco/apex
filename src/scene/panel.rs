//! The panel over the list: the actions, a one-line prompt or a form.

use super::*;

/// The box of an open panel, which sits in the window's bottom right corner.
pub(super) fn panel_rect(view: &PanelView, width: f32, height: f32) -> Rect {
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
pub(super) fn panel_row(view: &PanelView, panel: &Rect, index: usize) -> Rect {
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

/// How much of the window's height an open panel takes. `height` is the
/// window's.
pub fn panel_band(view: &PanelView, height: f32) -> Band {
    let Rect { top, bottom, .. } = panel_rect(view, WINDOW_WIDTH, height);
    Band { top, bottom }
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

pub(super) fn draw_panel(
    c: &mut Canvas,
    p: &Palette,
    view: &PanelView,
    (width, height): (f32, f32),
    caret_visible: bool,
    band: Band,
) {
    let rect = panel_rect(view, width, height);
    if !band.has(rect.top, rect.bottom) {
        return;
    }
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
            let prompt_w = c.text(&prompt_text, Font::Panel, &row, p.dim);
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
