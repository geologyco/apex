//! Icons on Linux: apex's own, and what `Icon=` in a `.desktop` file stands
//! for in the desktop's icon theme.
//!
//! Only the index helper reads theme icons. Many are SVGs, and the library
//! that draws those is large, so it is loaded only once one is needed.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use crate::canvas::c::*;
use crate::plugin::{Icon, Stock};

/// Side of an icon in pixels: twice the size it is drawn at, for sharp edges
/// on scaled displays.
const PX: u32 = 52;

/// An icon, drawn by `draw` on a canvas of [`PX`] a side. `None` when it
/// says it could not.
fn drawn(draw: impl FnOnce(*mut Cairo) -> bool) -> Option<Icon> {
    let mut bgra = vec![0u8; (PX * PX * 4) as usize];
    let side = PX as c_int;
    let ok = unsafe {
        let surface =
            cairo_image_surface_create_for_data(bgra.as_mut_ptr(), ARGB32, side, side, side * 4);
        let cr = cairo_create(surface);
        cairo_surface_destroy(surface);
        let ok = draw(cr);
        cairo_destroy(cr);
        ok
    };
    ok.then(|| Icon::new(PX, PX, bgra))
}

/// One of the plain icons.
pub fn stock(which: Stock) -> Option<Icon> {
    Some(Icon::glyph(which))
}

/// Apex's own icon: the PNG of 48 pixels in `apex.ico`.
pub fn app() -> Option<Icon> {
    static PNG: [u8; 4073] = *include_bytes!("../../../assets/apex.ico")
        .split_at(4569)
        .1
        .first_chunk()
        .unwrap();

    png(&PNG)
}

fn png(bytes: &[u8]) -> Option<Icon> {
    unsafe extern "C" fn read(rest: *mut c_void, out: *mut u8, len: u32) -> c_int {
        /// `CAIRO_STATUS_READ_ERROR`
        const READ_ERROR: c_int = 10;
        let rest = unsafe { &mut *rest.cast::<&[u8]>() };
        let Some((now, later)) = rest.split_at_checked(len as usize) else {
            return READ_ERROR;
        };
        unsafe { out.copy_from_nonoverlapping(now.as_ptr(), now.len()) }
        *rest = later;
        0
    }

    let mut rest = bytes;
    let closure: *mut &[u8] = &mut rest;
    scaled(unsafe { cairo_image_surface_create_from_png_stream(read, closure.cast()) })
}

/// A picture in any of the formats that websites have theirs in.
pub fn decode(bytes: &[u8]) -> Option<Icon> {
    if bytes.starts_with(b"\x89PNG") {
        return png(bytes);
    }
    if bytes.trim_ascii_start().starts_with(b"<") {
        type Open = unsafe extern "C" fn(*const u8, usize, *mut *mut c_void) -> *mut c_void;
        return unsafe {
            let open: Open = function(RSVG, c"rsvg_handle_new_from_data")?;
            svg(open(bytes.as_ptr(), bytes.len(), null_mut()))
        };
    }
    png(&to_png(bytes)?)
}

/// The rest of the formats, by way of the library that GTK reads them with.
fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    const PIXBUF: &CStr = c"libgdk_pixbuf-2.0.so.0";
    type New = unsafe extern "C" fn() -> *mut c_void;
    type Write = unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut *mut c_void) -> c_int;
    type Close = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> c_int;
    type Get = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type Save = unsafe extern "C" fn(
        *mut c_void,
        *mut *mut u8,
        *mut usize,
        *const c_char,
        *mut *mut c_char,
        *mut *mut c_char,
        *mut *mut c_void,
    ) -> c_int;
    unsafe {
        let new: New = function(PIXBUF, c"gdk_pixbuf_loader_new")?;
        let write: Write = function(PIXBUF, c"gdk_pixbuf_loader_write")?;
        let close: Close = function(PIXBUF, c"gdk_pixbuf_loader_close")?;
        let get: Get = function(PIXBUF, c"gdk_pixbuf_loader_get_pixbuf")?;
        let save: Save = function(PIXBUF, c"gdk_pixbuf_save_to_bufferv")?;
        let loader = new();
        let read = write(loader, bytes.as_ptr(), bytes.len(), null_mut()) != 0;
        // It has to be closed in any case.
        let read = close(loader, null_mut()) != 0 && read;
        let (mut png, mut size) = (null_mut(), 0);
        let none = null_mut();
        let picture = if read { get(loader) } else { null_mut() };
        let done = !picture.is_null()
            && save(
                picture,
                &mut png,
                &mut size,
                c"png".as_ptr(),
                none,
                none,
                null_mut(),
            ) != 0;
        let copy = done.then(|| std::slice::from_raw_parts(png, size).to_vec());
        g_free(png.cast());
        g_object_unref(loader);
        copy
    }
}

/// The icon for a file in a source folder. Only scripts have one; the rest
/// get the generic one in the index.
pub fn from_path(path: &str) -> Option<Icon> {
    crate::script::is_script(path)
        .then(|| stock(Stock::Script))
        .flatten()
}

/// The icon in an image file: an SVG by its name, else a PNG.
fn from_file(path: &Path) -> Option<Icon> {
    let name = CString::new(path.to_str()?).ok()?;
    if path.extension().is_some_and(|e| e == "svg") {
        type Open = unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> *mut c_void;
        return unsafe {
            let open: Open = function(RSVG, c"rsvg_handle_new_from_file")?;
            svg(open(name.as_ptr(), null_mut()))
        };
    }
    scaled(unsafe { cairo_image_surface_create_from_png(name.as_ptr()) })
}

/// Takes over `image`, and fits it into an icon.
fn scaled(image: *mut Surface) -> Option<Icon> {
    unsafe {
        let (width, height) = (
            cairo_image_surface_get_width(image) as f64,
            cairo_image_surface_get_height(image) as f64,
        );
        let ok = cairo_surface_status(image) == 0 && width > 0.0 && height > 0.0;
        let icon = ok.then(|| {
            drawn(|cr| {
                let scale = PX as f64 / width.max(height);
                cairo_scale(cr, scale, scale);
                let side = width.max(height);
                cairo_set_source_surface(cr, image, (side - width) / 2.0, (side - height) / 2.0);
                cairo_paint_with_alpha(cr, 1.0);
                true
            })
        });
        cairo_surface_destroy(image);
        icon.flatten()
    }
}

const RSVG: &CStr = c"librsvg-2.so.2";

/// A function of a library that is only loaded once it is needed, and need
/// not be there. `F` has to be the type of it.
unsafe fn function<F>(library: &CStr, name: &CStr) -> Option<F> {
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    unsafe {
        let library = dlopen(library.as_ptr(), RTLD_LAZY);
        if library.is_null() {
            crate::dlog!("icon: some cannot be drawn without {name:?}");
            return None;
        }
        let function = dlsym(library, name.as_ptr());
        (!function.is_null()).then(|| std::mem::transmute_copy(&function))
    }
}

/// Takes over an SVG that the library has opened, and draws it.
unsafe fn svg(handle: *mut c_void) -> Option<Icon> {
    type Render =
        unsafe extern "C" fn(*mut c_void, *mut Cairo, *const [f64; 4], *mut *mut c_void) -> c_int;
    if handle.is_null() {
        return None;
    }
    unsafe {
        let render: Render = function(RSVG, c"rsvg_handle_render_document")?;
        let whole = [0.0, 0.0, PX as f64, PX as f64];
        let icon = drawn(|cr| render(handle, cr, &whole, null_mut()) != 0);
        g_object_unref(handle);
        icon
    }
}

/// The folders of the desktop's icon theme and those it falls back on, the
/// best ones first.
pub struct Themes(Vec<PathBuf>);

impl Themes {
    /// Reads the themes the way the freedesktop.org specification has it:
    /// the chosen one, what it inherits from, then hicolor, where apps put
    /// their own.
    pub fn load() -> Self {
        let data = crate::apps::data_dirs();
        let mut bases: Vec<PathBuf> = data.iter().map(|d| d.join("icons")).collect();
        bases.push(crate::config::expand_home("~/.icons").into());

        let mut names: Vec<String> = Vec::from_iter(crate::setup::desktop_setting("icon-theme"));
        let mut dirs = Vec::new();
        let mut next = 0;
        // One past the end is hicolor, last however early a theme names it.
        while next <= names.len() {
            let name = names.get(next).map_or("hicolor", String::as_str);
            let homes: Vec<PathBuf> = bases
                .iter()
                .map(|b| b.join(name))
                .filter(|h| h.is_dir())
                .collect();
            next += 1;
            let index = homes
                .iter()
                .find_map(|h| std::fs::read_to_string(h.join("index.theme")).ok())
                .unwrap_or_default();
            let (folders, parents) = parse_index(&index);
            for folder in folders {
                dirs.extend(homes.iter().map(|h| h.join(folder)).filter(|d| d.is_dir()));
            }
            for parent in parents {
                if parent != "hicolor" && !names.iter().any(|n| n == parent) {
                    names.push(parent.to_string());
                }
            }
        }
        dirs.extend(data.iter().map(|d| d.join("pixmaps")));
        Self(dirs)
    }

    /// The icon an `Icon=` value names: a file, or a name in the themes.
    pub fn get(&self, name: &str) -> Option<Icon> {
        if name.starts_with('/') {
            return from_file(Path::new(name));
        }
        // Some give a file name where only its stem belongs.
        let name = name
            .strip_suffix(".png")
            .or(name.strip_suffix(".svg"))
            .unwrap_or(name);
        self.0
            .iter()
            .flat_map(|dir| ["png", "svg"].map(|ext| dir.join(format!("{name}.{ext}"))))
            .filter(|file| file.is_file())
            .find_map(|file| from_file(&file))
    }
}

/// The folders an `index.theme` lists, the ones whose icons suit [`PX`] best
/// first, and the themes it inherits from.
fn parse_index(text: &str) -> (Vec<&str>, Vec<&str>) {
    let mut parents = Vec::new();
    // Per folder: the size of its icons, the smallest and largest they may
    // be drawn at (0 for that size alone), and the pixels to one of these.
    let mut folders: Vec<(&str, [u32; 4])> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            folders.push((name, [0, 0, 0, 1]));
        } else if let Some((key, value)) = line.split_once('=')
            && let Some((_, [size, min, max, scale])) = folders.last_mut()
        {
            let number = value.trim().parse().unwrap_or(0);
            match key.trim() {
                "Inherits" => parents = value.split(',').map(str::trim).collect(),
                "Size" => *size = number,
                "MinSize" => *min = number,
                "MaxSize" => *max = number,
                "Scale" => *scale = number,
                _ => {}
            }
        }
    }
    // Which also drops the `[Icon Theme]` group itself, as it has no size.
    folders.retain(|(_, [size, ..])| *size > 0);
    // Larger icons shrink well, so they go before smaller ones.
    folders.sort_by_key(|(_, [size, min, max, scale])| {
        let or_size = |n: &u32| if *n == 0 { *size } else { *n } * scale;
        (
            PX.saturating_sub(or_size(max)),
            or_size(min).saturating_sub(PX),
        )
    });
    (folders.into_iter().map(|(name, _)| name).collect(), parents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_folders_go_by_how_well_their_icons_fit() {
        let text = "[Icon Theme]\nName=X\nInherits=Papa, hicolor\nDirectories=ignored\n\
                    [16x16/apps]\nSize=16\n\
                    [48x48/apps]\nSize=48\nType=Threshold\n\
                    [256x256/apps]\nSize=256\n\
                    [32x32@2/apps]\nSize=32\nScale=2\n\
                    [scalable/apps]\nMinSize=1\nSize=128\nMaxSize=256\nType=Scalable\n";
        let (folders, parents) = parse_index(text);
        assert_eq!(
            folders,
            [
                "scalable/apps",
                "32x32@2/apps",
                "256x256/apps",
                "48x48/apps",
                "16x16/apps"
            ]
        );
        assert_eq!(parents, ["Papa", "hicolor"]);
    }

    #[test]
    fn the_icon_of_apex_has_something_on_it() {
        let icon = app().unwrap();
        assert_eq!(icon.bgra().len(), (icon.width * icon.height * 4) as usize);
        assert!(icon.bgra().iter().any(|b| *b > 0));
    }
}
