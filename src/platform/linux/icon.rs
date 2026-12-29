//! Icons on Linux: the plain ones apex draws itself, and what `Icon=` in a
//! `.desktop` file stands for in the desktop's icon theme.
//!
//! Only the index helper reads theme icons. Many are SVGs, and the library
//! that draws those is large, so it is loaded only once one is needed.

use std::ffi::{CString, c_char, c_int, c_void};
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

/// One of the plain icons, in a gray that shows on light and dark alike.
pub fn stock(which: Stock) -> Option<Icon> {
    // Lines through these points, on a square of 24.
    let lines: &[&[(f64, f64)]] = match which {
        Stock::Application => &[&[
            (5.0, 5.0),
            (19.0, 5.0),
            (19.0, 19.0),
            (5.0, 19.0),
            (5.0, 5.0),
        ]],
        Stock::Folder => &[&[
            (3.0, 6.5),
            (9.0, 6.5),
            (11.0, 9.0),
            (21.0, 9.0),
            (21.0, 19.0),
            (3.0, 19.0),
            (3.0, 6.5),
        ]],
        Stock::Internet => &[&[(3.5, 12.0), (20.5, 12.0)]],
        Stock::Script => &[
            &[
                (3.5, 5.0),
                (20.5, 5.0),
                (20.5, 19.0),
                (3.5, 19.0),
                (3.5, 5.0),
            ],
            &[(7.0, 9.5), (10.0, 12.0), (7.0, 14.5)],
            &[(12.5, 15.0), (16.5, 15.0)],
        ],
    };
    drawn(|cr| unsafe {
        cairo_scale(cr, PX as f64 / 24.0, PX as f64 / 24.0);
        cairo_set_source_rgba(cr, 0.557, 0.557, 0.596, 1.0);
        cairo_set_line_width(cr, 1.6);
        cairo_set_line_cap(cr, ROUND);
        cairo_set_line_join(cr, ROUND);
        for points in lines {
            cairo_new_sub_path(cr);
            for (x, y) in *points {
                cairo_line_to(cr, *x, *y);
            }
        }
        if which == Stock::Internet {
            // The rest of a globe: its outline, and a meridian on either side.
            cairo_new_sub_path(cr);
            cairo_arc(cr, 12.0, 12.0, 8.5, 0.0, std::f64::consts::TAU);
            for x in [6.5, 17.5] {
                cairo_move_to(cr, 12.0, 3.5);
                cairo_curve_to(cr, x, 9.0, x, 15.0, 12.0, 20.5);
            }
        }
        cairo_stroke(cr);
        true
    })
}

/// Apex's own icon: the PNG of 48 pixels in `apex.ico`.
pub fn app() -> Option<Icon> {
    static PNG: [u8; 4073] = *include_bytes!("../../../assets/apex.ico")
        .split_at(4569)
        .1
        .first_chunk()
        .unwrap();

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

    let mut rest = &PNG[..];
    let closure: *mut &[u8] = &mut rest;
    scaled(unsafe { cairo_image_surface_create_from_png_stream(read, closure.cast()) })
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
        return svg(&name);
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

type Open = unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> *mut c_void;
type Render =
    unsafe extern "C" fn(*mut c_void, *mut Cairo, *const [f64; 4], *mut *mut c_void) -> c_int;

/// The functions apex needs of librsvg.
struct Rsvg {
    open: Open,
    render: Render,
}

fn rsvg() -> Option<&'static Rsvg> {
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    static RSVG: std::sync::OnceLock<Option<Rsvg>> = std::sync::OnceLock::new();
    RSVG.get_or_init(|| unsafe {
        let library = dlopen(c"librsvg-2.so.2".as_ptr(), RTLD_LAZY);
        if library.is_null() {
            crate::dlog!("icon: no librsvg, so no SVG icons");
            return None;
        }
        let open = dlsym(library, c"rsvg_handle_new_from_file".as_ptr());
        let render = dlsym(library, c"rsvg_handle_render_document".as_ptr());
        if open.is_null() || render.is_null() {
            return None;
        }
        Some(Rsvg {
            open: std::mem::transmute::<*mut c_void, Open>(open),
            render: std::mem::transmute::<*mut c_void, Render>(render),
        })
    })
    .as_ref()
}

fn svg(path: &std::ffi::CStr) -> Option<Icon> {
    let rsvg = rsvg()?;
    unsafe {
        let handle = (rsvg.open)(path.as_ptr(), null_mut());
        if handle.is_null() {
            return None;
        }
        let whole = [0.0, 0.0, PX as f64, PX as f64];
        let icon = drawn(|cr| (rsvg.render)(handle, cr, &whole, null_mut()) != 0);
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
    fn apex_and_the_plain_icons_have_something_on_them() {
        let plain = [
            Stock::Application,
            Stock::Folder,
            Stock::Internet,
            Stock::Script,
        ];
        for icon in plain.map(stock).into_iter().chain([app()]) {
            let icon = icon.unwrap();
            assert_eq!(icon.bgra().len(), (icon.width * icon.height * 4) as usize);
            assert!(icon.bgra().iter().any(|b| *b > 0));
        }
    }
}
