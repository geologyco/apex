//! Icons on macOS: apex's own, those that Finder has for apps, and pictures.

use objc2::AnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSCompositingOperation, NSGraphicsContext, NSImage, NSWorkspace};
use objc2_core_graphics::{CGContext, CGInterpolationQuality};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};

use crate::canvas::{bitmap, image_of};
use crate::platform::unix::{APP_ICON, ico};
use crate::plugin::{Icon, Stock};

/// Side of an icon in pixels: twice the size it is drawn at, as most Macs
/// have two pixels to a point.
const PX: u32 = 52;

/// One of the plain icons.
pub fn stock(which: Stock) -> Option<Icon> {
    Some(Icon::glyph(which))
}

/// Apex's own icon.
pub fn app() -> Option<Icon> {
    decode(&APP_ICON)
}

/// A picture in any of the formats that websites have theirs in.
pub fn decode(bytes: &[u8]) -> Option<Icon> {
    autoreleasepool(|_| {
        let bytes = match ico::best(bytes, PX) {
            Some(ico::Picture::Png(bytes)) => bytes,
            Some(ico::Picture::Pixels(icon)) => {
                let size = NSSize::new(icon.width as f64, icon.height as f64);
                let image = image_of(&icon)?;
                let image = NSImage::initWithCGImage_size(NSImage::alloc(), &image, size);
                return drawn(&image);
            }
            None => bytes,
        };
        let data = NSData::with_bytes(bytes);
        drawn(&*NSImage::initWithData(NSImage::alloc(), &data)?)
    })
}

/// The icon for a file in a source folder.
pub fn from_path(path: &str) -> Option<Icon> {
    if crate::script::is_script(path) {
        return stock(Stock::Script);
    }
    autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        drawn(&workspace.iconForFile(&NSString::from_str(path)))
    })
}

/// `image` as an icon, as large as fits. Of one that comes in several sizes,
/// the system takes what suits best.
fn drawn(image: &NSImage) -> Option<Icon> {
    let (size, side) = (image.size(), PX as f64);
    let larger = size.width.max(size.height);
    if size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    let (width, height) = (size.width * side / larger, size.height * side / larger);
    let place = NSRect::new(
        NSPoint::new((side - width) / 2.0, (side - height) / 2.0),
        NSSize::new(width, height),
    );
    let mut bgra = vec![0u8; (PX * PX * 4) as usize];
    {
        let on = unsafe { bitmap(bgra.as_mut_ptr().cast(), PX as usize, PX as usize)? };
        CGContext::set_interpolation_quality(Some(&on), CGInterpolationQuality::High);
        let on = NSGraphicsContext::graphicsContextWithCGContext_flipped(&on, false);
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&on));
        let over = NSCompositingOperation::SourceOver;
        image.drawInRect_fromRect_operation_fraction(place, NSRect::ZERO, over, 1.0);
        NSGraphicsContext::restoreGraphicsState_class();
    }
    Some(Icon::new(PX, PX, bgra))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(icon: &Icon) -> usize {
        let bgra = icon.bgra();
        assert_eq!(bgra.len(), (icon.width * icon.height * 4) as usize);
        bgra.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count()
    }

    #[test]
    fn apex_and_an_app_have_an_icon_with_something_on_it() {
        assert!(seen(&app().unwrap()) > 500);
        let finder = from_path("/System/Library/CoreServices/Finder.app").unwrap();
        assert!(seen(&finder) > 1000);
    }

    #[test]
    fn pictures_are_read_on_several_threads_at_once() {
        // Red over all of it.
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\">\
                    <rect width=\"8\" height=\"8\" fill=\"#f00\"/></svg>";
        std::thread::scope(|threads| {
            for _ in 0..4 {
                threads.spawn(|| {
                    for _ in 0..20 {
                        assert!(seen(&decode(&APP_ICON).unwrap()) > 500);
                        let red = decode(svg).unwrap();
                        assert_eq!(red.bgra()[..4], [0, 0, 255, 255]);
                    }
                });
            }
        });
        assert!(decode(b"<!doctype html>").is_none());
        assert!(decode(b"").is_none());
    }
}
