//! What the scene is drawn with on macOS: Core Graphics and Core Text.
//!
//! The view hands over the context it is asked to draw in, which is in
//! points - one to a DIP - from its top left corner. The blur behind it and
//! the window's shadow are the system's affair (see `window`).

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use objc2_app_kit::{NSFont, NSFontWeightRegular, NSFontWeightSemibold};
use objc2_core_foundation::{
    CFAttributedString, CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType,
    CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGBlendMode, CGColorRenderingIntent, CGColorSpace,
    CGContext, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, CGPath, kCGColorSpaceSRGB,
};
use objc2_core_text::{
    CTFont, CTFontSymbolicTraits, CTLine, CTLineBoundsOptions, CTLineTruncationType,
    kCTFontAttributeName, kCTForegroundColorFromContextAttributeName,
};

use crate::editor::from_utf16;
use crate::plugin::Icon;
use crate::scene::{Band, Color, Font, Ink, Placement, Rect};

/// The window's rounded corners, which the rim just inside its edge follows.
pub const CORNER: f32 = 11.5;

/// The Return key in the bottom bar.
pub const ENTER: &str = "\u{21a9}";

/// How solid the background is over the blur, for an `[appearance] opacity`.
pub fn tint(opacity: f32) -> f32 {
    opacity
}

/// Nothing here fails: without memory, the libraries end the program.
pub type Error = std::convert::Infallible;

pub struct Canvas {
    /// What a frame is drawn on. The window's, set before each frame.
    pub context: Option<CFRetained<CGContext>>,
    /// Pixels to one DIP.
    scale: CGFloat,
    /// What colours are given in.
    srgb: Option<CFRetained<CGColorSpace>>,
    /// One per [`Font`], in its order.
    fonts: Vec<Loaded>,
    /// The icons that have been drawn, by their address.
    icons: HashMap<*const Icon, Picture>,
    /// Multiplies the alpha of everything drawn.
    opacity: f32,
}

/// A [`Font`], ready to set text in.
struct Loaded {
    attributes: CFRetained<CFDictionary<CFString, CFType>>,
    ascent: f32,
    descent: f32,
    /// What a text that is cut short ends in.
    ellipsis: CFRetained<CTLine>,
}

struct Picture {
    image: Option<CFRetained<CGImage>>,
    /// Keeps its address from being reused.
    _icon: Arc<Icon>,
}

/// Four bytes to a pixel: blue, green, red and alpha, premultiplied.
const BGRA: CGBitmapInfo =
    CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0);

fn srgb() -> Option<CFRetained<CGColorSpace>> {
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
}

/// Something to draw on that keeps its pixels in `bgra`, or in memory of its
/// own when that is null.
pub unsafe fn bitmap(
    bgra: *mut c_void,
    width: usize,
    height: usize,
) -> Option<CFRetained<CGContext>> {
    unsafe {
        let srgb = srgb();
        CGBitmapContextCreate(bgra, width, height, 8, width * 4, srgb.as_deref(), BGRA.0)
    }
}

/// An icon as the system has pictures.
pub fn image_of(icon: &Icon) -> Option<CFRetained<CGImage>> {
    let (width, height) = (icon.width as usize, icon.height as usize);
    let bytes = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&icon.bgra())));
    unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            srgb().as_deref(),
            BGRA,
            bytes.as_deref(),
            null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

impl Loaded {
    fn new(font: Font, name: Option<&str>) -> Self {
        let style = font.style();
        let font = typeface(name, style.size as CGFloat, style.semibold);
        unsafe {
            let own_color = CFBoolean::new(true);
            let attributes = CFDictionary::<CFString, CFType>::from_slices(
                &[
                    kCTFontAttributeName,
                    kCTForegroundColorFromContextAttributeName,
                ],
                &[&font, own_color],
            );
            Self {
                ellipsis: line("\u{2026}", &attributes),
                attributes,
                ascent: font.ascent() as f32,
                descent: font.descent() as f32,
            }
        }
    }
}

/// A font by the name of its family, or the system's own.
fn typeface(name: Option<&str>, size: CGFloat, semibold: bool) -> CFRetained<CTFont> {
    if let Some(name) = name {
        unsafe {
            let named = CTFont::with_name(&CFString::from_str(name), size, null());
            // One that is not there is answered with another.
            let family = named.family_name().to_string().to_lowercase();
            if name.to_lowercase().starts_with(&family) {
                let bold = CTFontSymbolicTraits::TraitBold;
                let bolder = || named.copy_with_symbolic_traits(0.0, null(), bold, bold);
                return semibold.then(bolder).flatten().unwrap_or(named);
            }
        }
        crate::dlog!("canvas: there is no font {name}");
    }
    let weight = unsafe {
        if semibold {
            NSFontWeightSemibold
        } else {
            NSFontWeightRegular
        }
    };
    let font = NSFont::systemFontOfSize_weight(size, weight);
    let font: &CTFont = font.as_ref();
    font.into()
}

fn line(text: &str, attributes: &CFDictionary<CFString, CFType>) -> CFRetained<CTLine> {
    let text = CFString::from_str(text);
    unsafe {
        let text = CFAttributedString::new(None, Some(&text), Some(attributes.as_opaque()));
        CTLine::with_attributed_string(&text.expect("memory for a line of text"))
    }
}

fn width_of(line: &CTLine) -> f32 {
    unsafe { line.typographic_bounds(null_mut(), null_mut(), null_mut()) as f32 }
}

fn cg(rect: &Rect) -> CGRect {
    CGRect {
        origin: CGPoint {
            x: rect.left as CGFloat,
            y: rect.top as CGFloat,
        },
        size: CGSize {
            width: (rect.right - rect.left) as CGFloat,
            height: (rect.bottom - rect.top) as CGFloat,
        },
    }
}

impl Canvas {
    /// One that sets text in `font`, or in the system's own.
    pub fn new(font: Option<&str>) -> Result<Self, Error> {
        Ok(Self {
            context: None,
            scale: 1.0,
            srgb: srgb(),
            fonts: Font::ALL.map(|f| Loaded::new(f, font)).into(),
            icons: HashMap::new(),
            opacity: 1.0,
        })
    }

    /// Let go of what is quick to make again, while there is no window.
    pub fn rest(&mut self) {
        self.icons = HashMap::new();
        self.context = None;
    }

    fn on(&self) -> Option<&CGContext> {
        self.context.as_deref()
    }

    /// To a whole pixel.
    fn snap(&self, dips: f32) -> CGFloat {
        (dips as CGFloat * self.scale).round() / self.scale
    }

    /// The whole pixels that `rect` is on.
    fn pixels(&self, rect: &Rect) -> CGRect {
        let least = |dips: f32| (dips as CGFloat * self.scale).floor() / self.scale;
        let most = |dips: f32| (dips as CGFloat * self.scale).ceil() / self.scale;
        let (x, y) = (least(rect.left), least(rect.top));
        CGRect {
            origin: CGPoint { x, y },
            size: CGSize {
                width: most(rect.right) - x,
                height: most(rect.bottom) - y,
            },
        }
    }

    /// Start drawing the part of a frame that is in `band`: what is there
    /// goes, and `background` takes its place. False when there is nothing to
    /// draw it on.
    pub fn begin(&mut self, place: &Placement, band: Band, background: Color) -> bool {
        self.scale = place.dpi as CGFloat / 96.0;
        self.opacity = 1.0;
        let Some(on) = self.on() else { return false };
        let height = (place.height as CGFloat / self.scale) as f32;
        // Whole pixels, so that nothing is blended with what was there.
        let band = self.pixels(&Rect {
            left: 0.0,
            top: band.top.max(0.0),
            right: (place.width as CGFloat / self.scale) as f32,
            bottom: band.bottom.min(height),
        });
        let on = Some(on);
        CGContext::save_g_state(on);
        CGContext::clip_to_rect(on, band);
        CGContext::set_fill_color_space(on, self.srgb.as_deref());
        CGContext::set_stroke_color_space(on, self.srgb.as_deref());
        CGContext::set_interpolation_quality(on, CGInterpolationQuality::High);
        // It makes letters bolder, more than is wanted of light ones on dark.
        CGContext::set_should_smooth_fonts(on, false);
        // Letters are upright only where y goes up, which here it does not.
        let upright = CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        CGContext::set_text_matrix(on, upright);
        self.color(background);
        CGContext::set_blend_mode(on, CGBlendMode::Copy);
        CGContext::fill_rect(on, band);
        CGContext::set_blend_mode(on, CGBlendMode::Normal);
        self.opacity = place.opacity;
        true
    }

    /// Finish the frame.
    pub fn end(&mut self) {
        CGContext::restore_g_state(self.on());
    }

    /// Fill and draw in this colour from here on.
    fn color(&self, c: Color) {
        let parts = [c.r, c.g, c.b, c.a * self.opacity].map(CGFloat::from);
        unsafe {
            CGContext::set_fill_color(self.on(), parts.as_ptr());
            CGContext::set_stroke_color(self.on(), parts.as_ptr());
        }
    }

    /// Make a square with round corners what is filled or drawn next.
    fn round_rect(&self, rect: &Rect, radius: f32) {
        let rect = cg(rect);
        // More than there is room for ends the program.
        let radius = (radius as CGFloat)
            .min(rect.size.width / 2.0)
            .min(rect.size.height / 2.0)
            .max(0.0);
        let path = unsafe { CGPath::with_rounded_rect(rect, radius, radius, null()) };
        CGContext::add_path(self.on(), Some(&path));
    }

    pub fn fill(&self, rect: &Rect, color: Color) {
        self.color(color);
        CGContext::fill_rect(self.on(), cg(rect));
    }

    pub fn fill_round(&self, rect: &Rect, radius: f32, color: Color) {
        self.color(color);
        self.round_rect(rect, radius);
        CGContext::fill_path(self.on());
    }

    /// A line one DIP wide, centred on the edge of `rect`.
    pub fn stroke_round(&self, rect: &Rect, radius: f32, color: Color) {
        self.color(color);
        self.round_rect(rect, radius);
        CGContext::set_line_width(self.on(), 1.0);
        CGContext::stroke_path(self.on());
    }

    /// Draw only inside `rect` until [`Self::unclip`].
    pub fn clip(&self, rect: &Rect) {
        CGContext::save_g_state(self.on());
        CGContext::clip_to_rect(self.on(), self.pixels(rect));
    }

    pub fn unclip(&self) {
        CGContext::restore_g_state(self.on());
    }

    pub fn image(&mut self, icon: &Arc<Icon>, rect: &Rect, alpha: f32) {
        let picture = self.icons.entry(Arc::as_ptr(icon));
        let picture = picture.or_insert_with(|| Picture {
            image: image_of(icon),
            _icon: icon.clone(),
        });
        let image = picture.image.clone();
        // On whole pixels, so that it is sharp.
        let (left, top) = (self.snap(rect.left), self.snap(rect.top));
        let side = self.snap(rect.right - rect.left);
        let on = self.on();
        CGContext::save_g_state(on);
        // Pictures too are upright only where y goes up.
        CGContext::translate_ctm(on, left, top + side);
        CGContext::scale_ctm(on, 1.0, -1.0);
        CGContext::set_alpha(on, (alpha * self.opacity) as CGFloat);
        let place = CGRect {
            origin: CGPoint::ZERO,
            size: CGSize {
                width: side,
                height: side,
            },
        };
        CGContext::draw_image(on, place, image.as_deref());
        CGContext::restore_g_state(on);
    }

    /// Draw `text`, and return how wide it came out.
    pub fn text(&self, text: &str, font: Font, rect: &Rect, color: Color) -> f32 {
        let Some(on) = self.on().filter(|_| !text.is_empty()) else {
            return 0.0;
        };
        let style = font.style();
        let font = &self.fonts[font as usize];
        let mut line = line(text, &font.attributes);
        let mut width = width_of(&line);
        let most = rect.right - rect.left;
        // Given just the room it was measured to need, it is not cut short.
        if !style.runs_on && width > most + 0.1 {
            let end = CTLineTruncationType::End;
            // Nothing when there is no room for that either.
            let cut = unsafe { line.truncated_line(most as f64, end, Some(&font.ellipsis)) };
            let Some(cut) = cut else { return 0.0 };
            line = cut;
            width = width_of(&line);
        }
        let left = if style.right {
            rect.right - width
        } else {
            rect.left
        };
        let top = if style.middle {
            (rect.top + rect.bottom - font.ascent - font.descent) / 2.0
        } else {
            rect.top
        };
        self.color(color);
        // Letters stand on a whole pixel, or their feet blur.
        let foot = self.snap(top + font.ascent);
        CGContext::set_text_position(Some(on), left as CGFloat, foot);
        unsafe { line.draw(on) }
        width
    }

    /// Width of `text` in DIPs.
    pub fn measure(&self, text: &str, font: Font) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        width_of(&line(text, &self.fonts[font as usize].attributes))
    }

    /// The box the visible glyph pixels of `text` occupy, relative to where
    /// it is drawn from.
    pub fn ink(&self, text: &str, font: Font) -> Option<Ink> {
        if text.is_empty() {
            return None;
        }
        let font = &self.fonts[font as usize];
        let options = CTLineBoundsOptions::UseGlyphPathBounds;
        let ink = unsafe { line(text, &font.attributes).bounds_with_options(options) };
        Some(Ink {
            left: ink.origin.x as f32,
            top: font.ascent - (ink.origin.y + ink.size.height) as f32,
            width: ink.size.width as f32,
            height: ink.size.height as f32,
        })
    }

    /// The byte offset in `text` nearest to `x` DIPs from its start.
    pub fn hit(&self, text: &str, font: Font, x: f32) -> Option<usize> {
        let line = line(text, &self.fonts[font as usize].attributes);
        let at = CGPoint {
            x: x as CGFloat,
            y: 0.0,
        };
        // An empty one has none, which is a number below 0.
        let units = unsafe { line.string_index_for_position(at) }.max(0);
        Some(from_utf16(text, units as usize))
    }
}

#[cfg(test)]
impl Canvas {
    /// Draw in memory, in place of a window.
    pub fn without_window(&mut self, place: &Placement) {
        let scale = place.dpi as CGFloat / 96.0;
        let (width, height) = (place.width as usize, place.height as usize);
        self.context = unsafe { bitmap(null_mut(), width, height) };
        // As the view's own is.
        CGContext::translate_ctm(self.on(), 0.0, place.height as CGFloat);
        CGContext::scale_ctm(self.on(), scale, -scale);
    }

    /// What was drawn there: premultiplied BGRA.
    pub fn drawn(&self) -> Vec<u8> {
        use objc2_core_graphics::{CGBitmapContextGetData, CGBitmapContextGetHeight};
        let on = self.on();
        let size =
            CGBitmapContextGetHeight(on) * objc2_core_graphics::CGBitmapContextGetBytesPerRow(on);
        let bytes = CGBitmapContextGetData(on).cast::<u8>();
        unsafe { std::slice::from_raw_parts(bytes, size) }.to_vec()
    }
}
