//! What the scene is drawn with on Windows: Direct2D + DirectWrite. The
//! render target is DPI-aware, so the scene's logical DIPs scale per-monitor
//! automatically.
//!
//! The scene is drawn into a 32-bit premultiplied DIB and copied into the
//! window in `WM_PAINT` (see [`Canvas::blit`]). DWM honours the DIB's
//! alpha (see `window::setup_frame`), so wherever the frame is
//! transparent the compositor's live blur shows through. Software Direct2D
//! into a DIB creates no swap chain, so it is cheaper than an hwnd target.

use std::collections::HashMap;
use std::sync::Arc;

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::core::*;
use windows_numerics::Vector2;

pub use windows::core::Error;

use crate::plugin::Icon;
use crate::scene::{Band, Color, Font, INK_BOX, INPUT_H, Ink, Placement, Rect};

/// The window's rounded corners, which the rim just inside its edge follows.
/// Windows cuts them itself.
pub const CORNER: f32 = 8.0;

/// The Enter key in the bottom bar.
pub const ENTER: &str = "\u{21b5}";

/// How solid the background is over a blur, for an `[appearance] opacity`.
/// Behind the blur is a material of the theme's own colour, so no more than
/// that.
pub fn tint(opacity: f32) -> f32 {
    opacity
}

pub struct Canvas {
    dwrite: IDWriteFactory,
    d2d: ID2D1Factory,
    /// One per [`Font`], in its order.
    formats: Vec<IDWriteTextFormat>,
    target: Option<Target>,
    /// Multiplies the alpha of everything drawn.
    opacity: f32,
}

/// Device-dependent resources, recreated if the target is lost or the window
/// changes size.
struct Target {
    rt: ID2D1DCRenderTarget,
    dib: Dib,
    dpi: f32,
    /// Recoloured for each thing drawn.
    brush: ID2D1SolidColorBrush,
    /// D2D copies of the icons drawn so far, by the address of the icon,
    /// which being here keeps from being reused. Dropped with the target
    /// (i.e. every hide), so it stays small.
    icons: HashMap<*const Icon, (Arc<Icon>, ID2D1Bitmap)>,
}

/// A 32bpp top-down DIB selected into a memory DC: the pixels the window is
/// made of. Physical pixels.
struct Dib {
    hdc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: u32,
    height: u32,
}

impl Dib {
    unsafe fn new(width: u32, height: u32) -> Result<Self> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                return Err(Error::from_thread());
            }
            let previous = SelectObject(hdc, bitmap.into());
            Ok(Self {
                hdc,
                bitmap,
                previous,
                width,
                height,
            })
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

fn d2d_rect(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

fn rounded(r: &Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: d2d_rect(r),
        radiusX: radius,
        radiusY: radius,
    }
}

impl Canvas {
    /// One that sets text in `font`, or in the system's own. For one that is
    /// not there, Windows takes another.
    pub fn new(font: Option<&str>) -> Result<Self> {
        let family = HSTRING::from(font.unwrap_or("Segoe UI"));
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let formats = Font::ALL
                .iter()
                .map(|font| {
                    let style = font.style();
                    let format = dwrite.CreateTextFormat(
                        &family,
                        None,
                        if style.semibold {
                            DWRITE_FONT_WEIGHT_SEMI_BOLD
                        } else {
                            DWRITE_FONT_WEIGHT_NORMAL
                        },
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        style.size,
                        w!("en-us"),
                    )?;
                    if style.middle {
                        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    }
                    if style.right {
                        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                    }
                    if style.runs_on {
                        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    }
                    Ok(format)
                })
                .collect::<Result<_>>()?;
            Ok(Self {
                dwrite,
                d2d,
                formats,
                target: None,
                opacity: 1.0,
            })
        }
    }

    /// Let go of the pixels and the icons, while there is no window. The
    /// letters drawn so far stay, in the factory: drawing them again would
    /// be half of a summon, and they are about a megabyte.
    pub fn rest(&mut self) {
        self.target = None;
    }

    /// Make sure a target of the right size exists.
    ///
    /// The DIB is the window's size in physical pixels, so any change of
    /// height (results coming and going) or DPI rebuilds it. That is cheap -
    /// one allocation and a brush - and far simpler than keeping an
    /// oversized bitmap around.
    unsafe fn ensure_target(&mut self, width: u32, height: u32, dpi: f32) -> Result<()> {
        if let Some(t) = &self.target
            && t.dib.width == width
            && t.dib.height == height
            && t.dpi == dpi
        {
            return Ok(());
        }
        self.target = None;
        unsafe {
            let dib = Dib::new(width.max(1), height.max(1))?;
            // Software rasterizer: our scene is trivial (one small window,
            // redraws only on input) and skipping D3D/DXGI device creation
            // saves ~50MB of process memory. CPU cost per frame is <1ms.
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 0.0,
                dpiY: 0.0,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = self.d2d.CreateDCRenderTarget(&props)?;
            let bounds = RECT {
                left: 0,
                top: 0,
                right: dib.width as i32,
                bottom: dib.height as i32,
            };
            rt.BindDC(dib.hdc, &bounds)?;
            rt.SetDpi(dpi, dpi);
            self.target = Some(Target {
                brush: rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
                icons: HashMap::new(),
                dib,
                dpi,
                rt,
            });
            Ok(())
        }
    }

    /// Start drawing the part of a frame that is in `band`: what is there
    /// goes, and `background` takes its place. False when there is nothing to
    /// draw it on.
    pub fn begin(&mut self, place: &Placement, band: Band, background: Color) -> bool {
        self.opacity = place.opacity;
        unsafe {
            if let Err(e) = self.ensure_target(place.width, place.height, place.dpi) {
                crate::dlog!("canvas: target creation failed: {e}");
                return false;
            }
            let rt = &self.target().rt;
            rt.BeginDraw();
            let part = D2D_RECT_F {
                left: 0.0,
                top: band.top,
                right: f32::MAX,
                bottom: band.bottom,
            };
            rt.PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.Clear(Some(&d2d_color(background)));
        }
        true
    }

    /// Finish the frame, so its pixels are final.
    pub fn end(&mut self) {
        unsafe {
            self.target().rt.PopAxisAlignedClip();
            if let Err(e) = self.target().rt.EndDraw(None, None) {
                crate::dlog!("canvas: EndDraw failed: {e}");
                if e.code() == D2DERR_RECREATE_TARGET {
                    self.target = None;
                    return;
                }
            }
            // GDI-compatible target: make sure the DIB bits are final before
            // the window reads them.
            let _ = GdiFlush();
        }
    }

    /// Copy the last drawn frame into `hdc`, the window's paint DC. The DIB
    /// is premultiplied BGRA and `BitBlt` copies its alpha verbatim, which DWM
    /// honours for this window (see `window::setup_frame`).
    pub fn blit(&self, hdc: HDC) {
        if let Some(t) = &self.target {
            unsafe {
                let _ = BitBlt(
                    hdc,
                    0,
                    0,
                    t.dib.width as i32,
                    t.dib.height as i32,
                    Some(t.dib.hdc),
                    0,
                    0,
                    SRCCOPY,
                );
            }
        }
    }

    /// The target of the frame being drawn, which [`Self::begin`] made.
    fn target(&self) -> &Target {
        self.target.as_ref().expect("between begin and end")
    }

    unsafe fn brush(&self, color: Color) -> &ID2D1SolidColorBrush {
        let brush = &self.target().brush;
        unsafe {
            brush.SetColor(&d2d_color(color));
            brush.SetOpacity(self.opacity);
        }
        brush
    }

    pub fn fill(&self, rect: &Rect, color: Color) {
        unsafe {
            let brush = self.brush(color);
            self.target().rt.FillRectangle(&d2d_rect(rect), brush);
        }
    }

    pub fn fill_round(&self, rect: &Rect, radius: f32, color: Color) {
        unsafe {
            let brush = self.brush(color);
            self.target()
                .rt
                .FillRoundedRectangle(&rounded(rect, radius), brush);
        }
    }

    /// A line one DIP wide, centred on the edge of `rect`.
    pub fn stroke_round(&self, rect: &Rect, radius: f32, color: Color) {
        unsafe {
            let brush = self.brush(color);
            self.target()
                .rt
                .DrawRoundedRectangle(&rounded(rect, radius), brush, 1.0, None);
        }
    }

    /// Draw only inside `rect` until [`Self::unclip`].
    pub fn clip(&self, rect: &Rect) {
        unsafe {
            self.target()
                .rt
                .PushAxisAlignedClip(&d2d_rect(rect), D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }

    pub fn unclip(&self) {
        unsafe { self.target().rt.PopAxisAlignedClip() }
    }

    pub fn image(&mut self, icon: &Arc<Icon>, rect: &Rect, alpha: f32) {
        let opacity = self.opacity * alpha;
        let Some(t) = &mut self.target else { return };
        unsafe {
            if let Some(bmp) = icon_bitmap(&t.rt, &mut t.icons, icon) {
                t.rt.DrawBitmap(
                    &bmp,
                    Some(&d2d_rect(rect)),
                    opacity,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    /// Draw `text`, and return how wide it came out.
    pub fn text(&self, text: &str, font: Font, rect: &Rect, color: Color) -> f32 {
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if text.is_empty() {
            return 0.0;
        }
        let Some(layout) = self.layout(text, font, width.max(0.0), height) else {
            return 0.0;
        };
        let at = Vector2 {
            X: rect.left,
            Y: rect.top,
        };
        unsafe {
            let brush = self.brush(color);
            self.target()
                .rt
                .DrawTextLayout(at, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        width_of(&layout)
    }

    fn layout(&self, text: &str, font: Font, w: f32, h: f32) -> Option<IDWriteTextLayout> {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            self.dwrite
                .CreateTextLayout(&units, &self.formats[font as usize], w, h)
                .ok()
        }
    }

    /// Width of `text` in DIPs.
    pub fn measure(&self, text: &str, font: Font) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.layout(text, font, 8192.0, 512.0)
            .map_or(0.0, |layout| width_of(&layout))
    }

    /// The box the visible glyph pixels of `text` occupy, relative to the
    /// top-left of an `INK_BOX` square it is laid out in. DirectWrite's
    /// overhang metrics are the distances from that box's edges to the
    /// outermost ink, positive outwards.
    pub fn ink(&self, text: &str, font: Font) -> Option<Ink> {
        if text.is_empty() {
            return None;
        }
        let layout = self.layout(text, font, INK_BOX, INK_BOX)?;
        let oh = unsafe { layout.GetOverhangMetrics() }.ok()?;
        let left = -oh.left;
        let top = -oh.top;
        let right = INK_BOX + oh.right;
        let bottom = INK_BOX + oh.bottom;
        Some(Ink {
            left,
            top,
            width: (right - left).max(0.0),
            height: (bottom - top).max(0.0),
        })
    }

    /// The byte offset in `text` nearest to `x` DIPs from its start.
    pub fn hit(&self, text: &str, font: Font, x: f32) -> Option<usize> {
        let layout = self.layout(text, font, 8192.0, INPUT_H)?;
        let mut trailing = BOOL(0);
        let mut inside = BOOL(0);
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            layout
                .HitTestPoint(x, INPUT_H / 2.0, &mut trailing, &mut inside, &mut metrics)
                .ok()?;
        }
        let mut units_left = metrics.textPosition as usize
            + if trailing.as_bool() {
                metrics.length as usize
            } else {
                0
            };
        // UTF-16 index back to a byte offset.
        let mut bytes = 0;
        for c in text.chars() {
            let len16 = c.len_utf16();
            if len16 > units_left {
                break;
            }
            units_left -= len16;
            bytes += c.len_utf8();
        }
        Some(bytes)
    }
}

fn width_of(layout: &IDWriteTextLayout) -> f32 {
    let mut m = DWRITE_TEXT_METRICS::default();
    match unsafe { layout.GetMetrics(&mut m) } {
        Ok(()) => m.widthIncludingTrailingWhitespace,
        Err(_) => 0.0,
    }
}

/// Get (or create) the per-target D2D bitmap for an icon.
unsafe fn icon_bitmap(
    rt: &ID2D1RenderTarget,
    cache: &mut HashMap<*const Icon, (Arc<Icon>, ID2D1Bitmap)>,
    icon: &Arc<Icon>,
) -> Option<ID2D1Bitmap> {
    let key = Arc::as_ptr(icon);
    if let Some((_, b)) = cache.get(&key) {
        return Some(b.clone());
    }
    unsafe {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = rt
            .CreateBitmap(
                D2D_SIZE_U {
                    width: icon.width,
                    height: icon.height,
                },
                Some(icon.bgra().as_ptr() as *const core::ffi::c_void),
                icon.width * 4,
                &props,
            )
            .ok()?;
        cache.insert(key, (icon.clone(), bmp.clone()));
        Some(bmp)
    }
}

#[cfg(test)]
impl Canvas {
    /// Draw without a window, which it does anyway: see [`Self::blit`].
    pub fn without_window(&mut self, _: &Placement) {}

    /// What was drawn: premultiplied BGRA.
    pub fn drawn(&self) -> Vec<u8> {
        let dib = &self.target().dib;
        let mut section = DIBSECTION::default();
        unsafe {
            GetObjectW(
                dib.bitmap.into(),
                size_of::<DIBSECTION>() as i32,
                Some((&raw mut section).cast()),
            );
            let bits = section.dsBm.bmBits as *const u8;
            std::slice::from_raw_parts(bits, (dib.width * dib.height * 4) as usize).to_vec()
        }
    }
}
