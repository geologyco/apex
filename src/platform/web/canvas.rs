//! What the scene is drawn with in a web page: a canvas of the page's.

use std::collections::HashMap;
use std::sync::Arc;

use super::page;
use crate::plugin::Icon;
use crate::scene::{Band, Color, Font, Ink, Placement, Rect};

/// The page rounds the window off, at this.
pub const CORNER: f32 = 11.5;

pub const ENTER: &str = "\u{21b5}";

pub fn tint(opacity: f32) -> f32 {
    opacity
}

pub type Error = std::convert::Infallible;

pub struct Canvas {
    opacity: f32,
    /// Those the page has, by their address, which they keep while here.
    icons: HashMap<*const Icon, Arc<Icon>>,
}

/// `0xRRGGBBAA`.
fn packed(c: Color, opacity: f32) -> u32 {
    let byte = |part: f32| (part * 255.0).round() as u32;
    byte(c.r) << 24 | byte(c.g) << 16 | byte(c.b) << 8 | byte(c.a * opacity)
}

impl Canvas {
    pub fn new(_font: Option<&str>) -> Result<Self, Error> {
        Ok(Self {
            opacity: 1.0,
            icons: HashMap::new(),
        })
    }

    pub fn rest(&mut self) {
        self.icons = HashMap::new();
        page::forget();
    }

    pub fn begin(&mut self, place: &Placement, _all: Band, background: Color) -> bool {
        self.opacity = place.opacity;
        let scale = place.dpi / 96.0;
        page::begin(place.width, place.height, scale, packed(background, 1.0));
        true
    }

    pub fn end(&mut self) {}

    pub fn fill(&self, rect: &Rect, color: Color) {
        self.fill_round(rect, 0.0, color);
    }

    pub fn fill_round(&self, r: &Rect, radius: f32, color: Color) {
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        page::fill(
            r.left,
            r.top,
            width,
            height,
            radius,
            packed(color, self.opacity),
        );
    }

    pub fn stroke_round(&self, r: &Rect, radius: f32, color: Color) {
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        page::stroke(
            r.left,
            r.top,
            width,
            height,
            radius,
            packed(color, self.opacity),
        );
    }

    pub fn clip(&self, r: &Rect) {
        page::clip(r.left, r.top, r.right - r.left, r.bottom - r.top);
    }

    pub fn unclip(&self) {
        page::unclip();
    }

    pub fn image(&mut self, icon: &Arc<Icon>, rect: &Rect, alpha: f32) {
        let id = Arc::as_ptr(icon);
        self.icons.entry(id).or_insert_with(|| {
            unsafe { page::picture(id as usize, icon.bgra().as_ptr(), icon.width) }
            icon.clone()
        });
        let side = rect.right - rect.left;
        page::image(id as usize, rect.left, rect.top, side, alpha * self.opacity);
    }

    /// How wide `text` is, and where its line and its ink are: how far the
    /// line reaches above and below the letters' feet, and the same for the
    /// ink, whose left edge comes first.
    fn metrics(&self, text: &str, font: Font) -> (f32, [f32; 4]) {
        let style = font.style();
        let mut ink = [0.0; 4];
        let (at, len) = (text.as_ptr(), text.len());
        let width = unsafe { page::measure(at, len, style.size, style.semibold, &mut ink) };
        (width, ink)
    }

    pub fn text(&self, text: &str, font: Font, rect: &Rect, color: Color) -> f32 {
        let style = font.style();
        let foot = if style.middle {
            // Where capitals and digits, not the line, are in the middle.
            (rect.top + rect.bottom) / 2.0 + style.size * 0.36
        } else {
            rect.top + style.size
        };
        let width = if style.runs_on {
            f32::INFINITY
        } else {
            rect.right - rect.left
        };
        let x = if style.right { rect.right } else { rect.left };
        let (at, len) = (text.as_ptr(), text.len());
        let color = packed(color, self.opacity);
        unsafe {
            page::text(
                at,
                len,
                style.size,
                style.semibold,
                style.right,
                x,
                foot,
                width,
                color,
            )
        }
    }

    pub fn measure(&self, text: &str, font: Font) -> f32 {
        self.metrics(text, font).0
    }

    pub fn ink(&self, text: &str, font: Font) -> Option<Ink> {
        let (_, [left, right, above, below]) = self.metrics(text, font);
        Some(Ink {
            left,
            top: font.style().size - above,
            width: right - left,
            height: above + below,
        })
    }

    pub fn hit(&self, text: &str, font: Font, x: f32) -> Option<usize> {
        let ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
        let off = |at: usize| (self.measure(&text[..at], font) - x).abs();
        ends.min_by(|a, b| off(*a).total_cmp(&off(*b)))
    }
}
