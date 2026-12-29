//! The colours and the font: apex's own, and those the config has instead.

use super::Color;
use crate::config::Config;

pub(super) const fn rgba(rgb: u32, a: f32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

/// How the window looks. The config's part is read once; the system's, whether
/// it is dark and whether there is a blur, is for the window to set.
pub struct Look {
    /// Whether the compositor is blurring what is behind the window. The
    /// background is then a tint over that, and solid otherwise.
    pub translucent: bool,
    pub dark: bool,
    /// How strong that tint is: `[appearance] opacity`.
    pub(super) tint: f32,
    /// `[appearance] font`; the system's when there is none.
    pub(super) font: Option<String>,
    light: Palette,
    night: Palette,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            translucent: false,
            dark: true,
            tint: 0.5,
            font: None,
            light: LIGHT,
            night: DARK,
        }
    }
}

impl Look {
    pub fn read(&mut self, config: &Config) {
        let opacity = config.float("appearance", "opacity").unwrap_or(0.5);
        self.tint = opacity.clamp(0.0, 1.0);
        let font = config.string("appearance", "font").unwrap_or_default();
        self.font = (!font.is_empty()).then(|| font.to_string());
        self.light = LIGHT.with(|name| config.string("theme.light", name));
        self.night = DARK.with(|name| config.string("theme.dark", name));
    }

    pub(super) fn palette(&self) -> &Palette {
        if self.dark { &self.night } else { &self.light }
    }
}

/// `#rrggbb`, as see-through as the colour it replaces, or `#rrggbbaa`.
fn parse(text: &str, was: Color) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(rgba(value, was.a)),
        8 => Some(rgba(value >> 8, (value & 0xFF) as f32 / 255.0)),
        _ => None,
    }
}

impl Palette {
    /// These, but for the ones that `own` has by name.
    fn with<'a>(mut self, own: impl Fn(&str) -> Option<&'a str>) -> Self {
        let set = |name: &str, colors: &mut [&mut Color]| {
            for color in colors {
                if let Some(new) = own(name).and_then(|text| parse(text, **color)) {
                    **color = new;
                }
            }
        };
        set("background", &mut [&mut self.background]);
        // The fainter texts go with it, unless they are given too.
        let faint = &mut self.dim;
        set("text", &mut [&mut self.text, faint, &mut self.badge_fg]);
        set("dim", &mut [&mut self.dim, &mut self.badge_fg]);
        set("highlight", &mut [&mut self.select]);
        set("panel", &mut [&mut self.panel]);
        set("border", &mut [&mut self.border, &mut self.faint]);
        set("badge", &mut [&mut self.badge_bg, &mut self.badge_border]);
        set("selection", &mut [&mut self.selection]);
        set("scrollbar", &mut [&mut self.scrollbar]);
        self
    }
}

/// The colours of one appearance. Two exist, following the system's
/// light/dark setting; `[appearance] theme` pins either.
#[derive(Clone, Copy)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_changes_the_colours_it_names_and_no_others() {
        let config = Config::from_text(
            "[appearance]\nopacity = 7\nfont = 'Inter'\n[theme.dark]\ntext = '#ff0000'\n\
             highlight = '#00ff0080'\npanel = 'blue'\n[theme.light]\ntext = '#0000ff'\n",
        );
        let mut look = Look::default();
        look.read(&config);
        assert_eq!(look.tint, 1.0);
        assert_eq!(look.font.as_deref(), Some("Inter"));
        let same = |a: Color, b: Color| (a.r, a.g, a.b, a.a) == (b.r, b.g, b.b, b.a);
        let p = look.palette();
        assert!(same(p.text, rgba(0xFF0000, 1.0)));
        // As faint as before, in the new colour.
        assert!(same(p.dim, rgba(0xFF0000, DARK.dim.a)));
        assert!(same(p.select, rgba(0x00FF00, 128.0 / 255.0)));
        // What cannot be read is left as it was.
        assert!(same(p.panel, DARK.panel));
        assert!(same(p.background, DARK.background));
        look.dark = false;
        assert!(same(look.palette().text, rgba(0x0000FF, 1.0)));
    }
}
