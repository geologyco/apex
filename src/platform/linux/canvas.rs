//! What the scene is drawn with on Linux: Cairo and Pango, which every
//! desktop has. The few functions apex needs of them are declared here, in
//! place of the dozen crates their bindings come as.
//!
//! The scene is drawn straight into memory shared with the compositor (see
//! `window::Frames`), which blends it over what is behind the window. Any
//! blur there is the compositor's own.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::ffi::CString;
use std::ptr::null_mut;
use std::sync::Arc;

use crate::plugin::Icon;
use crate::scene::{Band, Color, Font, Ink, Placement, Rect};

/// The window's rounded corners, which the rim just inside its edge follows.
pub const CORNER: f32 = 11.5;

/// The Enter key in the bottom bar. Few Linux fonts have the arrow, and
/// loading one that does costs more than all the other text together, so it
/// is a word, set off by a second space.
pub const ENTER: &str = " Enter";

/// How solid the background is over a blur, for an `[appearance] opacity`.
/// The compositor only blurs, and a white page would make a dark window
/// gray, so the tint covers it twice.
pub fn tint(opacity: f32) -> f32 {
    1.0 - (1.0 - opacity) * (1.0 - opacity)
}

/// Nothing here fails: out of memory, both libraries end the program.
pub type Error = std::convert::Infallible;

pub mod c {
    use std::ffi::{c_char, c_int, c_uchar, c_uint, c_void};

    macro_rules! opaque {
        ($($name:ident)*) => { $(#[repr(C)] pub struct $name { _private: [u8; 0] })* };
    }
    opaque!(Cairo Surface Options FontMap Context Layout FontDesc);

    /// Pango's units to one of the canvas's.
    pub const SCALE: f32 = 1024.0;

    #[repr(C)]
    #[derive(Default)]
    pub struct Rectangle {
        pub x: c_int,
        pub y: c_int,
        pub width: c_int,
        pub height: c_int,
    }

    // cairo_format_t
    pub const ARGB32: c_int = 0;
    // cairo_operator_t
    pub const CLEAR: c_int = 0;
    pub const SOURCE: c_int = 1;
    pub const OVER: c_int = 2;
    // cairo_antialias_t
    pub const ANTIALIAS_DEFAULT: c_int = 0;
    pub const ANTIALIAS_NONE: c_int = 1;
    pub const ANTIALIAS_GRAY: c_int = 2;
    // cairo_hint_metrics_t
    pub const HINT_METRICS_OFF: c_int = 1;
    // PangoAlignment
    pub const LEFT: c_int = 0;
    pub const RIGHT: c_int = 2;
    // PangoEllipsizeMode
    pub const ELLIPSIZE_NONE: c_int = 0;
    pub const ELLIPSIZE_END: c_int = 3;
    // PangoWeight
    pub const SEMIBOLD: c_int = 600;

    pub type ReadFn = unsafe extern "C" fn(*mut c_void, *mut c_uchar, c_uint) -> c_int;

    #[link(name = "cairo")]
    unsafe extern "C" {
        pub fn cairo_create(surface: *mut Surface) -> *mut Cairo;
        pub fn cairo_destroy(cr: *mut Cairo);
        pub fn cairo_save(cr: *mut Cairo);
        pub fn cairo_restore(cr: *mut Cairo);
        pub fn cairo_scale(cr: *mut Cairo, x: f64, y: f64);
        pub fn cairo_identity_matrix(cr: *mut Cairo);
        pub fn cairo_set_operator(cr: *mut Cairo, operator: c_int);
        pub fn cairo_set_antialias(cr: *mut Cairo, antialias: c_int);
        pub fn cairo_set_source_rgba(cr: *mut Cairo, r: f64, g: f64, b: f64, a: f64);
        pub fn cairo_set_source_surface(cr: *mut Cairo, surface: *mut Surface, x: f64, y: f64);
        pub fn cairo_set_line_width(cr: *mut Cairo, width: f64);
        pub fn cairo_new_sub_path(cr: *mut Cairo);
        pub fn cairo_close_path(cr: *mut Cairo);
        pub fn cairo_move_to(cr: *mut Cairo, x: f64, y: f64);
        pub fn cairo_arc(cr: *mut Cairo, x: f64, y: f64, radius: f64, from: f64, to: f64);
        pub fn cairo_rectangle(cr: *mut Cairo, x: f64, y: f64, width: f64, height: f64);
        pub fn cairo_clip(cr: *mut Cairo);
        pub fn cairo_fill(cr: *mut Cairo);
        pub fn cairo_stroke(cr: *mut Cairo);
        pub fn cairo_paint(cr: *mut Cairo);
        pub fn cairo_paint_with_alpha(cr: *mut Cairo, alpha: f64);
        pub fn cairo_image_surface_create_for_data(
            data: *mut c_uchar,
            format: c_int,
            width: c_int,
            height: c_int,
            stride: c_int,
        ) -> *mut Surface;
        pub fn cairo_image_surface_create_from_png(path: *const c_char) -> *mut Surface;
        pub fn cairo_image_surface_create_from_png_stream(
            read: ReadFn,
            closure: *mut c_void,
        ) -> *mut Surface;
        pub fn cairo_image_surface_get_width(surface: *mut Surface) -> c_int;
        pub fn cairo_image_surface_get_height(surface: *mut Surface) -> c_int;
        pub fn cairo_surface_status(surface: *mut Surface) -> c_int;
        pub fn cairo_surface_destroy(surface: *mut Surface);
        pub fn cairo_font_options_create() -> *mut Options;
        pub fn cairo_font_options_destroy(options: *mut Options);
        pub fn cairo_font_options_set_antialias(options: *mut Options, antialias: c_int);
        pub fn cairo_font_options_set_hint_metrics(options: *mut Options, metrics: c_int);
    }

    #[link(name = "pango-1.0")]
    unsafe extern "C" {
        pub fn pango_font_map_create_context(map: *mut FontMap) -> *mut Context;
        pub fn pango_context_set_round_glyph_positions(context: *mut Context, round: c_int);
        pub fn pango_font_description_from_string(name: *const c_char) -> *mut FontDesc;
        pub fn pango_font_description_set_absolute_size(desc: *mut FontDesc, size: f64);
        pub fn pango_font_description_set_weight(desc: *mut FontDesc, weight: c_int);
        pub fn pango_font_description_free(desc: *mut FontDesc);
        pub fn pango_layout_new(context: *mut Context) -> *mut Layout;
        pub fn pango_layout_set_text(layout: *mut Layout, text: *const c_char, length: c_int);
        pub fn pango_layout_set_font_description(layout: *mut Layout, desc: *const FontDesc);
        pub fn pango_layout_set_width(layout: *mut Layout, width: c_int);
        pub fn pango_layout_set_alignment(layout: *mut Layout, alignment: c_int);
        pub fn pango_layout_set_ellipsize(layout: *mut Layout, ellipsize: c_int);
        pub fn pango_layout_set_auto_dir(layout: *mut Layout, auto: c_int);
        pub fn pango_layout_set_single_paragraph_mode(layout: *mut Layout, single: c_int);
        pub fn pango_layout_get_size(layout: *mut Layout, width: *mut c_int, height: *mut c_int);
        pub fn pango_layout_get_baseline(layout: *mut Layout) -> c_int;
        pub fn pango_layout_get_extents(
            layout: *mut Layout,
            ink: *mut Rectangle,
            logical: *mut Rectangle,
        );
        pub fn pango_layout_xy_to_index(
            layout: *mut Layout,
            x: c_int,
            y: c_int,
            index: *mut c_int,
            trailing: *mut c_int,
        ) -> c_int;
    }

    #[link(name = "pangocairo-1.0")]
    unsafe extern "C" {
        pub fn pango_cairo_font_map_get_default() -> *mut FontMap;
        pub fn pango_cairo_context_set_font_options(context: *mut Context, options: *const Options);
        pub fn pango_cairo_show_layout(cr: *mut Cairo, layout: *mut Layout);
    }

    #[link(name = "gobject-2.0")]
    unsafe extern "C" {
        pub fn g_object_unref(object: *mut c_void);
    }
}
use c::*;

pub struct Canvas {
    /// The memory a frame is drawn in, premultiplied BGRA without gaps
    /// between the rows. The window's, set before each frame.
    pub pixels: *mut u8,
    /// Only between [`Self::begin`] and [`Self::end`].
    cr: *mut Cairo,
    /// Pixels to one DIP.
    scale: f32,
    /// Reused for every text. Its fonts stay loaded in Pango's own font map
    /// when the canvas goes, so the next summon does not wait for them.
    /// Always in DIPs: told of the scale, Pango would look every font up
    /// again for each.
    layout: *mut Layout,
    /// One per [`Font`], in its order.
    fonts: Vec<*mut FontDesc>,
    /// The icons that have been drawn, by their address and their size.
    icons: HashMap<(*const Icon, i32), Scaled>,
    /// Multiplies the alpha of everything drawn.
    opacity: f32,
}

/// An icon at the size it is drawn at: scaling one takes ten times as long as
/// copying it.
struct Scaled {
    /// Keeps its address from being reused.
    _icon: Arc<Icon>,
    pixels: Vec<u8>,
}

impl Canvas {
    /// One that sets text in `font`, or in the desktop's own.
    pub fn new(font: Option<&str>) -> Result<Self, Error> {
        // Pango takes a list, and falls back along it.
        let family = CString::new(font.map_or("Sans".into(), |f| format!("{f}, Sans")));
        let family = family.unwrap_or(c"Sans".into());
        unsafe {
            let context = pango_font_map_create_context(pango_cairo_font_map_get_default());
            // Gray, since the colours of subpixel text show over a blur, and
            // measured without rounding, which would be to whole DIPs.
            let options = cairo_font_options_create();
            cairo_font_options_set_antialias(options, ANTIALIAS_GRAY);
            cairo_font_options_set_hint_metrics(options, HINT_METRICS_OFF);
            pango_cairo_context_set_font_options(context, options);
            cairo_font_options_destroy(options);
            pango_context_set_round_glyph_positions(context, 0);

            let layout = pango_layout_new(context);
            g_object_unref(context.cast());
            pango_layout_set_single_paragraph_mode(layout, 1);
            // Text that runs right to left still starts where it is put.
            pango_layout_set_auto_dir(layout, 0);

            let fonts = Font::ALL.map(|font| {
                let style = font.style();
                let desc = pango_font_description_from_string(family.as_ptr());
                pango_font_description_set_absolute_size(desc, (style.size * SCALE) as f64);
                if style.semibold {
                    pango_font_description_set_weight(desc, SEMIBOLD);
                }
                desc
            });
            Ok(Self {
                pixels: null_mut(),
                cr: null_mut(),
                scale: 1.0,
                layout,
                fonts: fonts.to_vec(),
                icons: HashMap::new(),
                opacity: 1.0,
            })
        }
    }

    /// Let go of what is quick to make again, while there is no window.
    pub fn rest(&mut self) {
        self.icons = HashMap::new();
        self.pixels = null_mut();
    }

    /// Start drawing the part of a frame that is in `band`: what is there
    /// goes, and `background` takes its place, but for the window's corners.
    /// False when there is nothing to draw it on.
    pub fn begin(&mut self, place: &Placement, band: Band, background: Color) -> bool {
        if self.pixels.is_null() {
            return false;
        }
        let (width, height) = (place.width as i32, place.height as i32);
        self.scale = place.dpi / 96.0;
        let scale = self.scale as f64;
        // Whole pixels, so that nothing is blended with what was there.
        let top = (band.top as f64 * scale).floor();
        let bottom = (band.bottom as f64 * scale).ceil().min(height as f64);
        self.opacity = 1.0;
        unsafe {
            let surface =
                cairo_image_surface_create_for_data(self.pixels, ARGB32, width, height, width * 4);
            self.cr = cairo_create(surface);
            cairo_surface_destroy(surface);
            cairo_rectangle(self.cr, 0.0, top, width as f64, bottom - top);
            cairo_clip(self.cr);
            cairo_set_line_width(self.cr, 1.0);
            // Filling and then clearing the corners is several times faster
            // than clearing and then filling a rounded shape.
            cairo_set_operator(self.cr, SOURCE);
            self.color(background);
            cairo_paint(self.cr);
            cairo_set_operator(self.cr, CLEAR);
            let radius = (CORNER as f64 + 0.5) * scale;
            let (right, bottom) = (width as f64, height as f64);
            for (i, (x, y)) in [(0.0, 0.0), (right, 0.0), (right, bottom), (0.0, bottom)]
                .into_iter()
                .enumerate()
            {
                let from = PI + FRAC_PI_2 * i as f64;
                let cx = if x == 0.0 { radius } else { right - radius };
                let cy = if y == 0.0 { radius } else { bottom - radius };
                cairo_move_to(self.cr, x, y);
                cairo_arc(self.cr, cx, cy, radius, from, from + FRAC_PI_2);
                cairo_close_path(self.cr);
            }
            cairo_fill(self.cr);
            cairo_set_operator(self.cr, OVER);
            cairo_scale(self.cr, scale, scale);
        }
        self.opacity = place.opacity;
        true
    }

    /// Finish the frame, so its pixels are final.
    pub fn end(&mut self) {
        unsafe { cairo_destroy(self.cr) }
        self.cr = null_mut();
    }

    fn color(&self, c: Color) {
        let alpha = (c.a * self.opacity) as f64;
        unsafe { cairo_set_source_rgba(self.cr, c.r as f64, c.g as f64, c.b as f64, alpha) }
    }

    fn rect(&self, r: &Rect) {
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        unsafe {
            cairo_rectangle(
                self.cr,
                r.left as f64,
                r.top as f64,
                width as f64,
                height as f64,
            );
        }
    }

    fn round_rect(&self, r: &Rect, radius: f32) {
        let radius = radius
            .min((r.right - r.left) / 2.0)
            .min((r.bottom - r.top) / 2.0)
            .max(0.0) as f64;
        let (left, right) = (r.left as f64 + radius, r.right as f64 - radius);
        let (top, bottom) = (r.top as f64 + radius, r.bottom as f64 - radius);
        unsafe {
            cairo_new_sub_path(self.cr);
            cairo_arc(self.cr, right, top, radius, -FRAC_PI_2, 0.0);
            cairo_arc(self.cr, right, bottom, radius, 0.0, FRAC_PI_2);
            cairo_arc(self.cr, left, bottom, radius, FRAC_PI_2, PI);
            cairo_arc(self.cr, left, top, radius, PI, PI + FRAC_PI_2);
            cairo_close_path(self.cr);
        }
    }

    pub fn fill(&self, rect: &Rect, color: Color) {
        self.color(color);
        self.rect(rect);
        unsafe { cairo_fill(self.cr) }
    }

    pub fn fill_round(&self, rect: &Rect, radius: f32, color: Color) {
        self.color(color);
        self.round_rect(rect, radius);
        unsafe { cairo_fill(self.cr) }
    }

    /// A line one DIP wide, centred on the edge of `rect`. Drawn a side and a
    /// corner at a time, since Cairo makes a mask of the box around whatever
    /// it draws at once, which here would be the whole window.
    pub fn stroke_round(&self, rect: &Rect, radius: f32, color: Color) {
        self.color(color);
        let r = radius
            .min((rect.right - rect.left) / 2.0)
            .min((rect.bottom - rect.top) / 2.0) as f64;
        let (x0, y0) = (rect.left as f64, rect.top as f64);
        let (x1, y1) = (rect.right as f64, rect.bottom as f64);
        let (width, height) = (x1 - x0 - 2.0 * r, y1 - y0 - 2.0 * r);
        unsafe {
            for (x, y, w, h) in [
                (x0 + r, y0 - 0.5, width, 1.0),
                (x0 + r, y1 - 0.5, width, 1.0),
                (x0 - 0.5, y0 + r, 1.0, height),
                (x1 - 0.5, y0 + r, 1.0, height),
            ] {
                cairo_rectangle(self.cr, x, y, w, h);
                cairo_fill(self.cr);
            }
            for (x, y, from) in [
                (x0 + r, y0 + r, PI),
                (x1 - r, y0 + r, PI + FRAC_PI_2),
                (x1 - r, y1 - r, 0.0),
                (x0 + r, y1 - r, FRAC_PI_2),
            ] {
                cairo_arc(self.cr, x, y, r, from, from + FRAC_PI_2);
                cairo_stroke(self.cr);
            }
        }
    }

    /// Draw only inside `rect` until [`Self::unclip`]. To whole pixels,
    /// which Cairo then need not blend at the edges, for speed.
    pub fn clip(&self, rect: &Rect) {
        unsafe {
            cairo_save(self.cr);
            cairo_set_antialias(self.cr, ANTIALIAS_NONE);
            self.rect(rect);
            cairo_clip(self.cr);
            cairo_set_antialias(self.cr, ANTIALIAS_DEFAULT);
        }
    }

    pub fn unclip(&self) {
        unsafe { cairo_restore(self.cr) }
    }

    pub fn image(&mut self, icon: &Arc<Icon>, rect: &Rect, alpha: f32) {
        // On whole pixels, so that it is only copied, and sharp.
        let pixels = |dips: f32| (dips * self.scale).round();
        let side = pixels(rect.right - rect.left) as i32;
        let (x, y) = (pixels(rect.left) as f64, pixels(rect.top) as f64);
        let key = (Arc::as_ptr(icon), side);
        let drawn = self.icons.entry(key).or_insert_with(|| Scaled {
            pixels: scaled(icon, side),
            _icon: icon.clone(),
        });
        unsafe {
            // Never written to, for all that Cairo asks for it to be.
            let pixels = drawn.pixels.as_mut_ptr();
            let surface = cairo_image_surface_create_for_data(pixels, ARGB32, side, side, side * 4);
            cairo_save(self.cr);
            cairo_identity_matrix(self.cr);
            cairo_set_source_surface(self.cr, surface, x, y);
            cairo_paint_with_alpha(self.cr, (alpha * self.opacity) as f64);
            cairo_restore(self.cr);
            cairo_surface_destroy(surface);
        }
    }

    /// Lay `text` out on one line, cut short with an ellipsis where it would
    /// be wider than `width`.
    fn lay_out(&self, text: &str, font: Font, width: Option<f32>) {
        let align = if font.style().right { RIGHT } else { LEFT };
        let (width, ellipsize) = match width {
            Some(w) => ((w.max(0.0) * SCALE) as i32, ELLIPSIZE_END),
            None => (-1, ELLIPSIZE_NONE),
        };
        unsafe {
            pango_layout_set_font_description(self.layout, self.fonts[font as usize]);
            pango_layout_set_width(self.layout, width);
            pango_layout_set_ellipsize(self.layout, ellipsize);
            pango_layout_set_alignment(self.layout, align);
            pango_layout_set_text(self.layout, text.as_ptr().cast(), text.len() as i32);
        }
    }

    /// The size of what was laid out last.
    fn size(&self) -> (f32, f32) {
        let (mut width, mut height) = (0, 0);
        unsafe { pango_layout_get_size(self.layout, &mut width, &mut height) }
        (width as f32 / SCALE, height as f32 / SCALE)
    }

    /// Draw `text`, and return how wide it came out.
    pub fn text(&self, text: &str, font: Font, rect: &Rect, color: Color) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let style = font.style();
        let width = rect.right - rect.left;
        self.lay_out(text, font, (!style.runs_on).then_some(width));
        let (width, height) = self.size();
        let top = if style.middle {
            (rect.top + rect.bottom - height) / 2.0
        } else {
            rect.top
        };
        self.color(color);
        unsafe {
            // Letters stand on a whole pixel, or their feet blur.
            let baseline = pango_layout_get_baseline(self.layout) as f32 / SCALE;
            let foot = ((top + baseline) * self.scale).round() / self.scale;
            cairo_move_to(self.cr, rect.left as f64, (foot - baseline) as f64);
            pango_cairo_show_layout(self.cr, self.layout);
        }
        width
    }

    /// Width of `text` in DIPs.
    pub fn measure(&self, text: &str, font: Font) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.lay_out(text, font, None);
        self.size().0
    }

    /// The box the visible glyph pixels of `text` occupy, relative to where
    /// it is drawn from.
    pub fn ink(&self, text: &str, font: Font) -> Option<Ink> {
        if text.is_empty() {
            return None;
        }
        self.lay_out(text, font, None);
        let mut ink = Rectangle::default();
        unsafe { pango_layout_get_extents(self.layout, &mut ink, null_mut()) }
        Some(Ink {
            left: ink.x as f32 / SCALE,
            top: ink.y as f32 / SCALE,
            width: ink.width as f32 / SCALE,
            height: ink.height as f32 / SCALE,
        })
    }

    /// The byte offset in `text` nearest to `x` DIPs from its start.
    pub fn hit(&self, text: &str, font: Font, x: f32) -> Option<usize> {
        self.lay_out(text, font, None);
        let (mut index, mut trailing) = (0, 0);
        unsafe {
            pango_layout_xy_to_index(
                self.layout,
                (x * SCALE) as i32,
                0,
                &mut index,
                &mut trailing,
            );
        }
        // `trailing` counts the characters to step over when `x` is in the
        // far half of one.
        let start = index as usize;
        let past = text[start..].chars().take(trailing as usize);
        Some(start + past.map(char::len_utf8).sum::<usize>())
    }
}

/// The pixels of `icon`, at `side` pixels a side.
fn scaled(icon: &Icon, side: i32) -> Vec<u8> {
    let mut to = vec![0; (side * side * 4) as usize];
    let (width, height) = (icon.width as i32, icon.height as i32);
    let mut from = icon.bgra().into_owned();
    unsafe {
        let surface =
            cairo_image_surface_create_for_data(to.as_mut_ptr(), ARGB32, side, side, side * 4);
        let cr = cairo_create(surface);
        cairo_surface_destroy(surface);
        let source = cairo_image_surface_create_for_data(
            from.as_mut_ptr(),
            ARGB32,
            width,
            height,
            width * 4,
        );
        cairo_scale(cr, side as f64 / width as f64, side as f64 / height as f64);
        cairo_set_source_surface(cr, source, 0.0, 0.0);
        cairo_paint(cr);
        cairo_surface_destroy(source);
        cairo_destroy(cr);
    }
    to
}

#[cfg(test)]
thread_local!(static MEMORY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) });

#[cfg(test)]
impl Canvas {
    /// Draw in memory that every canvas of a test shares, in place of a
    /// window's.
    pub fn without_window(&mut self, place: &Placement) {
        let size = (place.width * place.height * 4) as usize;
        MEMORY.with_borrow_mut(|memory| {
            memory.resize(size, 0);
            self.pixels = memory.as_mut_ptr();
        });
    }

    /// What was drawn there: premultiplied BGRA.
    pub fn drawn(&self) -> Vec<u8> {
        MEMORY.with_borrow(Vec::clone)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            for desc in &self.fonts {
                pango_font_description_free(*desc);
            }
            g_object_unref(self.layout.cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_lands_on_the_nearest_letter_of_any_length() {
        let c = Canvas::new(None).unwrap();
        // One, two, three and four bytes long.
        let text = "aé€😀z";
        let ends: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        for &end in &ends {
            let x = c.measure(&text[..end], Font::Input);
            assert_eq!(c.hit(text, Font::Input, x + 0.5), Some(end));
            assert_eq!(c.hit(text, Font::Input, x - 0.5), Some(end));
        }
        assert_eq!(c.hit(text, Font::Input, -50.0), Some(0));
        assert_eq!(c.hit(text, Font::Input, 5000.0), Some(text.len()));
        assert_eq!(c.hit("", Font::Input, 10.0), Some(0));
    }

    #[test]
    fn spaces_count_towards_the_width() {
        // Or the caret would stay put while they are typed.
        let c = Canvas::new(None).unwrap();
        assert_eq!(c.measure("", Font::Input), 0.0);
        assert!(c.measure("a  ", Font::Input) > c.measure("a ", Font::Input));
        assert!(c.measure("a ", Font::Input) > c.measure("a", Font::Input));
    }
}
