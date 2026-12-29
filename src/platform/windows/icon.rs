//! Turning Windows icon handles into the plain BGRA buffers the renderer
//! wants.
//!
//! Three sources, one output format: shell items (real app icons), the
//! shell's stock icon set (generic fallbacks) and picture files (those of
//! websites). All end up as premultiplied BGRA in a [`crate::plugin::Icon`],
//! which is device-independent and so survives render-target recreation.

use windows::Win32::Foundation::{E_NOTIMPL, SIZE};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_SVG_ATTRIBUTE_POD_TYPE_FLOAT, D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
    D2D1_SVG_ATTRIBUTE_STRING_TYPE_SVG, D2D1_SVG_VIEWBOX, D2D1CreateFactory, ID2D1DeviceContext5,
    ID2D1Factory,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, IStream,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SHGSI_ICON, SHGSI_LARGEICON,
    SHGetStockIconInfo, SHSTOCKICONINFO, SIID_APPLICATION, SIID_FOLDER, SIID_INTERNET,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
};
use windows::core::{Interface, PCWSTR, w};

use crate::plugin::{Icon, Stock};

/// Extraction size in physical pixels. Icons draw at 26 DIPs, so 48px stays
/// crisp up to roughly 185% scaling.
pub const ICON_PX: i32 = 48;

/// The shell's icon for a shell item. Works for desktop and packaged apps
/// alike.
pub fn from_shell_item(item: &IShellItem) -> Option<Icon> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let hbmp = factory
            .GetImage(
                SIZE {
                    cx: ICON_PX,
                    cy: ICON_PX,
                },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let pixels = from_hbitmap(hbmp).map(premultiply);
        let _ = DeleteObject(hbmp.into());
        pixels.map(Pixels::icon)
    }
}

/// The shell's icon for a file on disk, used by indexed source folders.
pub fn from_path(path: &str) -> Option<Icon> {
    unsafe {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        from_shell_item(&item)
    }
}

/// One of the plain icons: the shell's own where it has one.
pub fn stock(which: Stock) -> Option<Icon> {
    let id = match which {
        Stock::Application => SIID_APPLICATION,
        Stock::Folder => SIID_FOLDER,
        Stock::Internet => SIID_INTERNET,
        _ => return Some(Icon::glyph(which)),
    };
    unsafe {
        let mut info = SHSTOCKICONINFO {
            cbSize: size_of::<SHSTOCKICONINFO>() as u32,
            ..Default::default()
        };
        SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_LARGEICON, &mut info).ok()?;
        let icon = from_hicon(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        icon
    }
}

/// Apex's own icon, embedded as resource 1 by `build.rs`. Used to mark rows
/// that are apex commands rather than something on the system.
pub fn app() -> Option<Icon> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        // MAKEINTRESOURCE(1): the integer *is* the "pointer".
        let handle = LoadImageW(
            Some(instance.into()),
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            ICON_PX,
            ICON_PX,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        let hicon = HICON(handle.0);
        let icon = from_hicon(hicon);
        let _ = DestroyIcon(hicon);
        icon
    }
}

/// A picture in any of the formats that websites have theirs in.
pub fn decode(bytes: &[u8]) -> Option<Icon> {
    unsafe { picture(bytes) }
        .inspect_err(|e| crate::dlog!("icon: not a picture: {e}"))
        .ok()
}

unsafe fn picture(bytes: &[u8]) -> windows::core::Result<Icon> {
    unsafe {
        // Done already on most threads this is called on.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        if bytes.trim_ascii_start().starts_with(b"<") {
            if bytes.windows(6).any(|w| w == b"<style") {
                return Err(E_NOTIMPL.into());
            }
            return svg(&wic, &stream);
        }
        let null = std::ptr::null();
        let decoder = wic.CreateDecoderFromStream(&stream, null, WICDecodeMetadataCacheOnDemand)?;
        // An .ico has one for each size: the smallest that is large enough,
        // or the largest there is.
        let side = ICON_PX as u32;
        let mut best: Option<(u32, _, u32, u32)> = None;
        for i in 0..decoder.GetFrameCount()? {
            let frame = decoder.GetFrame(i)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            let large = width.max(height);
            let rank = if large < side {
                u32::MAX - large
            } else {
                large
            };
            if best.as_ref().is_none_or(|(before, ..)| rank < *before) {
                best = Some((rank, frame, width, height));
            }
        }
        let (_, frame, width, height) = best.ok_or_else(windows::core::Error::empty)?;
        let premultiplied = wic.CreateFormatConverter()?;
        premultiplied.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        // As large as fits, in the middle.
        let fit = |of: u32| (of * side / width.max(height)).max(1);
        let (width, height) = (fit(width), fit(height));
        let scaled = wic.CreateBitmapScaler()?;
        scaled.Initialize(
            &premultiplied,
            width,
            height,
            WICBitmapInterpolationModeFant,
        )?;
        let mut bgra = vec![0; (side * side * 4) as usize];
        let at = ((side - height) / 2 * side + (side - width) / 2) * 4;
        scaled.CopyPixels(std::ptr::null(), side * 4, &mut bgra[at as usize..])?;
        Ok(Icon::new(side, side, bgra))
    }
}

/// Direct2D reads those, and the imaging library does not. It knows nothing of
/// style sheets, without which one that has them may come out all black.
unsafe fn svg(wic: &IWICImagingFactory, stream: &IStream) -> windows::core::Result<Icon> {
    let side = ICON_PX as u32;
    let size = D2D_SIZE_F {
        width: side as f32,
        height: side as f32,
    };
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    unsafe {
        let format = &GUID_WICPixelFormat32bppPBGRA;
        let bitmap = wic.CreateBitmap(side, side, format, WICBitmapCacheOnLoad)?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = d2d.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        let target: ID2D1DeviceContext5 = target.cast()?;
        let drawing = target.CreateSvgDocument(stream, size)?;
        let root = drawing.GetRoot()?;
        // One that only says how large it is would be drawn at that size.
        if !root.IsAttributeSpecified(w!("viewBox"), None).as_bool() {
            let length = |name| {
                let mut length = 0.0f32;
                let (kind, to) = (D2D1_SVG_ATTRIBUTE_POD_TYPE_FLOAT, &raw mut length);
                root.GetAttributeValue2(name, kind, to.cast(), size_of::<f32>() as u32)?;
                windows::core::Result::Ok(length)
            };
            let all = D2D1_SVG_VIEWBOX {
                width: length(w!("width"))?,
                height: length(w!("height"))?,
                ..Default::default()
            };
            let (kind, from) = (D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX, &raw const all);
            root.SetAttributeValue2(w!("viewBox"), kind, from.cast(), size_of_val(&all) as u32)?;
        }
        for name in [w!("width"), w!("height")] {
            root.SetAttributeValue3(name, D2D1_SVG_ATTRIBUTE_STRING_TYPE_SVG, w!("100%"))?;
        }
        target.BeginDraw();
        target.Clear(None);
        target.DrawSvgDocument(&drawing);
        target.EndDraw(None, None)?;
        let mut bgra = vec![0; (side * side * 4) as usize];
        bitmap.CopyPixels(std::ptr::null(), side * 4, &mut bgra)?;
        Ok(Icon::new(side, side, bgra))
    }
}

pub unsafe fn from_hicon(hicon: HICON) -> Option<Icon> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(hicon, &mut info).ok()?;
        let pixels = from_hbitmap(info.hbmColor).map(premultiply);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        pixels.map(Pixels::icon)
    }
}

/// What an [`Icon`] is made from.
struct Pixels {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl Pixels {
    fn icon(self) -> Icon {
        Icon::new(self.width, self.height, self.bgra)
    }
}

unsafe fn from_hbitmap(hbmp: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            hbmp.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut core::ffi::c_void),
        ) == 0
        {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        if w <= 0 || h <= 0 {
            return None;
        }

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let hdc = GetDC(None);
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut core::ffi::c_void),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, hdc);
        if lines == 0 {
            return None;
        }
        Some(Pixels {
            width: w as u32,
            height: h as u32,
            bgra,
        })
    }
}

/// Icon colour bitmaps carry *straight* alpha, those of the shell too, but
/// Direct2D - and the rest of this pipeline - expects it premultiplied. Taken
/// for that, their edges are too bright.
fn premultiply(mut icon: Pixels) -> Pixels {
    let (pixels, _) = icon.bgra.as_chunks_mut::<4>();
    // Legacy icons have no alpha channel at all, leaving it uniformly zero.
    // Taking that literally would render nothing, so read it as opaque.
    if pixels.iter().all(|p| p[3] == 0) {
        for p in pixels.iter_mut() {
            p[3] = 255;
        }
        return icon;
    }
    for p in pixels.iter_mut() {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a) / 255) as u8;
        }
    }
    icon
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon_of(bgra: Vec<u8>) -> Pixels {
        Pixels {
            width: (bgra.len() / 4) as u32,
            height: 1,
            bgra,
        }
    }

    #[test]
    fn premultiply_scales_colour_by_alpha() {
        // Half-transparent white -> half-intensity white.
        let out = premultiply(icon_of(vec![255, 255, 255, 128]));
        assert_eq!(out.bgra, vec![128, 128, 128, 128]);
    }

    #[test]
    fn fully_transparent_alpha_is_read_as_opaque() {
        // A legacy icon with no alpha channel must not vanish.
        let out = premultiply(icon_of(vec![10, 20, 30, 0, 40, 50, 60, 0]));
        assert_eq!(out.bgra, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn transparent_pixels_survive_alongside_opaque_ones() {
        let out = premultiply(icon_of(vec![255, 255, 255, 0, 255, 255, 255, 255]));
        assert_eq!(out.bgra, vec![0, 0, 0, 0, 255, 255, 255, 255]);
    }
}
