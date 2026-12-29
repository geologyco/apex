//! The colours.

use super::Color;

pub(super) const fn rgba(rgb: u32, a: f32) -> Color {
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
    pub background: Color,
    pub text: Color,
    pub dim: Color,
    /// Hairline separators.
    pub faint: Color,
    /// The highlighted row.
    pub select: Color,
    pub panel: Color,
    pub badge_bg: Color,
    pub badge_fg: Color,
    /// Hairline edge of the alias pill.
    pub badge_border: Color,
    /// Selected text.
    pub selection: Color,
    /// Hairline rim just inside the window edge - the "glass edge" that
    /// reads as frosted even over a dark backdrop, where the blur alone is
    /// invisible.
    pub border: Color,
    /// The scrollbar thumb, its faint track, and the thumb's halo (opposite
    /// polarity, so the thumb reads over a light or a dark backdrop).
    pub scrollbar: Color,
    pub scrollbar_track: Color,
    pub scrollbar_halo: Color,
}

// Over a dark desktop a dark tint on a dark blur is just dark, so the rim
// below is what keeps the window reading as glass rather than a solid slab.
pub(super) const DARK: Palette = Palette {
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

pub(super) const LIGHT: Palette = Palette {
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
