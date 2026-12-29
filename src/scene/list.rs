//! The list: its headings, its rows and its scrollbar.

use super::*;

pub(super) fn draw_list(c: &mut Canvas, p: &Palette, frame: &Frame, width: f32, band: Band) {
    let Frame {
        results,
        sections,
        scroll,
        ..
    } = *frame;
    let list_top = INPUT_H + 1.0;
    let list_bottom = list_top + LIST_VIEWPORT_H;
    let list = Rect {
        left: 0.0,
        top: list_top,
        right: width,
        bottom: list_bottom,
    };
    // Clip so scrolled rows cannot bleed over the input or bar.
    c.clip(&list);
    let seen = Band {
        top: band.top.max(list_top),
        bottom: band.bottom.min(list_bottom),
    };

    for (start, title) in sections {
        // A header sits directly above the row it introduces.
        let top = list_top + row_offset(sections, *start) - HEADER_H - scroll;
        if seen.has(top, top + HEADER_H) {
            let rect = Rect {
                left: PAD_X,
                top,
                right: width - PAD_X,
                bottom: top + HEADER_H,
            };
            c.text(title, Font::Header, &rect, p.dim);
        }
    }

    if results.is_empty() && seen.top < seen.bottom {
        let left = (width - c.measure(frame.note, Font::Title)).max(0.0) / 2.0;
        c.text(frame.note, Font::Title, &Rect { left, ..list }, p.dim);
    }

    // Only what is in view: the default list can hold every installed app.
    let rows = results.iter().enumerate();
    let rows = rows.map(|(i, item)| (i, item, list_top + row_offset(sections, i) - scroll));
    for (i, item, top) in rows
        .skip_while(|(.., top)| top + ROW_H <= seen.top)
        .take_while(|(.., top)| *top < seen.bottom)
    {
        let row = Rect {
            left: PAD_X,
            top,
            right: width - PAD_X,
            bottom: top + ROW_H,
        };
        if i == frame.selected {
            let rect = Rect {
                left: SEL_MARGIN,
                right: width - SEL_MARGIN,
                ..row
            };
            c.fill_round(&rect, 8.0, p.select);
        }
        // A row turned off in the sources view is drawn faded.
        let off = frame.dimmed.get(i).copied().unwrap_or(false);
        draw_row(c, p, item, &row, off);
    }
    c.unclip();

    if let Some(sb) = scrollbar(results.len(), sections.len(), scroll) {
        draw_scrollbar(c, p, &sb);
    }
}

fn draw_row(c: &mut Canvas, p: &Palette, item: &ResultItem, row: &Rect, off: bool) {
    if let Some(icon) = &item.icon {
        let top = row.top + (ROW_H - ICON_SIZE) / 2.0;
        let rect = Rect {
            left: row.left,
            top,
            right: row.left + ICON_SIZE,
            bottom: top + ICON_SIZE,
        };
        c.image(icon, &rect, if off { 0.35 } else { 1.0 });
    }

    // The type column on the right, and what follows the title, measured
    // first: a long title gives way to them.
    let mut taken = 0.0;
    if !item.subtitle.is_empty() {
        taken += c.text(&item.subtitle, Font::Subtitle, row, p.dim) + BADGE_GAP;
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

    // Walk a cursor along the row: title, then the dimmed category, then the
    // alias pill - the Raycast order.
    let mut cursor = row.left + ICON_SIZE + ICON_GAP;
    let title = Rect {
        left: cursor,
        right: (row.right - taken).max(cursor),
        ..*row
    };
    cursor += c.text(
        &item.title,
        Font::Title,
        &title,
        if off { p.dim } else { p.text },
    );

    // Category, in the same face as the title but dimmed.
    if !item.category.is_empty() {
        cursor += CATEGORY_GAP;
        let rect = Rect {
            left: cursor,
            ..*row
        };
        c.text(&item.category, Font::Title, &rect, p.dim);
        cursor += category_w;
    }

    // Alias pill, after the title (and category): the alias in capitals, its
    // ink centred both ways. Centring the ink rather than the font's line box
    // is what keeps capitals (no descenders) from floating high.
    let Some((text, ink)) = badge else { return };
    let left = cursor + BADGE_GAP;
    let pill = Rect {
        left,
        top: row.top + (ROW_H - BADGE_H) / 2.0,
        right: left + ink.width + BADGE_PAD_X * 2.0,
        bottom: row.top + (ROW_H + BADGE_H) / 2.0,
    };
    c.fill_round(&pill, 6.0, p.badge_bg);
    // Hairline edge, inset half a DIP so the stroke stays crisp - the key-cap
    // look.
    let edge = Rect {
        left: pill.left + 0.5,
        top: pill.top + 0.5,
        right: pill.right - 0.5,
        bottom: pill.bottom - 0.5,
    };
    c.stroke_round(&edge, 5.5, p.badge_border);
    // Origin such that the ink box lands in the middle of the pill. The box
    // is generous, so nothing wraps in it.
    let left = pill.left + BADGE_PAD_X - ink.left;
    let top = (pill.top + pill.bottom - ink.height) / 2.0 - ink.top;
    let rect = Rect {
        left,
        top,
        right: left + INK_BOX,
        bottom: top + INK_BOX,
    };
    c.text(&text, Font::Badge, &rect, p.badge_fg);
}

/// A thin rounded thumb on the right edge, sized and positioned by how far
/// through the content the scroll is - Raycast-style.
fn draw_scrollbar(c: &Canvas, p: &Palette, sb: &Scrollbar) {
    let r = SCROLLBAR_W / 2.0;
    // Faint track the whole viewport tall: the gutter reads as one even when
    // the thumb is small.
    let track = Rect {
        left: sb.x0,
        top: sb.track_top,
        right: sb.x1,
        bottom: sb.track_top + sb.track_h,
    };
    c.fill_round(&track, r, p.scrollbar_track);
    let thumb = Rect {
        left: sb.x0,
        top: sb.thumb_top,
        right: sb.x1,
        bottom: sb.thumb_top + sb.thumb_h,
    };
    let halo = Rect {
        left: thumb.left - SCROLLBAR_HALO,
        top: thumb.top - SCROLLBAR_HALO,
        right: thumb.right + SCROLLBAR_HALO,
        bottom: thumb.bottom + SCROLLBAR_HALO,
    };
    c.fill_round(&halo, r + SCROLLBAR_HALO, p.scrollbar_halo);
    c.fill_round(&thumb, r, p.scrollbar);
}
