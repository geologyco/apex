//! A web page: Apex itself, compiled to WebAssembly, for its website.
//!
//! Its files are in memory, and its apps, windows and scripts are samples that
//! `page.js` puts there. What a page cannot do, it says instead.

pub mod canvas;
pub mod window;

use std::path::Path;
use std::sync::Arc;

use crate::plugin::{Icon, Stock};
use page::say;

pub const TRAY: Option<&str> = None;
pub const CTRL: &str = "Ctrl+";
pub const DEFAULT_CONFIG: &str = include_str!("../../config/default.toml");
pub const DEFAULT_SCRIPT_FOLDERS: [&str; 1] = ["~/scripts"];

/// What `page.js` offers, by the names it has there. Texts go as where they
/// are and how long.
pub mod page {
    #[link(wasm_import_module = "page")]
    unsafe extern "C" {
        pub safe fn begin(width: u32, height: u32, scale: f32, background: u32);
        pub safe fn fill(x: f32, y: f32, width: f32, height: f32, radius: f32, color: u32);
        pub safe fn stroke(x: f32, y: f32, width: f32, height: f32, radius: f32, color: u32);
        pub safe fn clip(x: f32, y: f32, width: f32, height: f32);
        pub safe fn unclip();
        pub fn picture(id: usize, bgra: *const u8, side: u32);
        pub safe fn image(id: usize, x: f32, y: f32, side: f32, alpha: f32);
        pub safe fn forget();
        pub fn measure(
            text: *const u8,
            len: usize,
            size: f32,
            bold: bool,
            ink: *mut [f32; 4],
        ) -> f32;
        pub fn text(
            text: *const u8,
            len: usize,
            size: f32,
            bold: bool,
            right: bool,
            x: f32,
            foot: f32,
            width: f32,
            color: u32,
        ) -> f32;
        pub safe fn hide();
        fn did(what: *const u8, len: usize);
        fn open(link: *const u8, len: usize);
        fn copy(text: *const u8, len: usize);
        fn run(path: *const u8, len: usize);
        fn read(text: *const u8, len: usize);
    }

    /// Tell whoever is there what Apex would have done.
    pub fn say(what: &str) -> bool {
        unsafe { did(what.as_ptr(), what.len()) }
        true
    }

    pub fn open_link(link: &str) {
        unsafe { open(link.as_ptr(), link.len()) }
    }

    pub fn copy_text(text: &str) {
        unsafe { copy(text.as_ptr(), text.len()) }
    }

    /// For someone who cannot see the canvas.
    pub fn tell(text: &str) {
        unsafe { read(text.as_ptr(), text.len()) }
    }

    /// Have the page write what a script prints to `/printed`.
    pub fn run_script(path: &str) {
        unsafe { run(path.as_ptr(), path.len()) }
    }
}

/// The lines of one of the sample files, in their fields.
fn sample(path: &str) -> Vec<Vec<Arc<str>>> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let fields = |line: &str| line.split('\t').map(Arc::from).collect();
    text.lines().map(fields).collect()
}

pub mod apps {
    use super::*;
    use crate::appindex::IndexedApp;

    pub fn folders() -> Vec<std::path::PathBuf> {
        Vec::new()
    }

    pub fn list() -> Vec<IndexedApp> {
        let mut pictures = icon::samples().into_iter().skip(1);
        let apps = sample("/apps").into_iter();
        apps.map(|app| IndexedApp {
            name: app[0].clone(),
            app_id: app[0].clone(),
            icon: pictures.next().map(Arc::new),
        })
        .collect()
    }

    pub fn is_launchable(_path: &Path) -> bool {
        false
    }

    pub fn launch(app_id: &str) -> bool {
        say(&format!("{app_id} opens"))
    }

    pub fn can_elevate(_app_id: &str) -> bool {
        false
    }

    pub fn launch_as_admin(_app_id: &str) -> bool {
        false
    }

    pub fn file(app_id: &str) -> Option<String> {
        Some(format!("/apps/{app_id}"))
    }

    pub fn reveal(app_id: &str) -> bool {
        say(&format!("the folder of {app_id} opens"))
    }
}

pub mod icon {
    use super::*;

    /// Pixels to a side of the pictures in `/icons`.
    const PX: usize = 52;

    /// Apex's own, and one for each app.
    pub fn samples() -> Vec<Icon> {
        let bytes = std::fs::read("/icons").unwrap_or_default();
        let pictures = bytes.as_chunks::<{ PX * PX * 4 }>().0.iter();
        let icon = |bgra: &[u8; _]| Icon::new(PX as u32, PX as u32, bgra.to_vec());
        pictures.map(icon).collect()
    }

    pub fn stock(which: Stock) -> Option<Icon> {
        Some(Icon::glyph(which))
    }

    pub fn app() -> Option<Icon> {
        samples().into_iter().next()
    }

    pub fn from_path(_path: &str) -> Option<Icon> {
        None
    }

    pub fn decode(_bytes: &[u8]) -> Option<Icon> {
        None
    }
}

pub mod launch {
    use super::*;

    pub const REVEAL_LABEL: &str = "Show in Folder";

    pub fn open(target: &str, _program: Option<&str>) -> bool {
        if target.starts_with("https://") {
            page::open_link(target);
            return true;
        }
        say(&format!("{target} opens"))
    }

    pub fn reveal(path: &str) -> bool {
        say(&format!("the folder of {path} opens"))
    }
}

pub mod script {
    use super::*;
    pub use crate::config::Window;

    pub struct Reading;

    pub fn is_script(path: &str) -> bool {
        [".sh", ".py", ".ps1"].iter().any(|end| path.ends_with(end))
    }

    pub fn run(path: &str, args: &[String], _window: Window, _admin: bool) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        say(&[&[name.to_string()], args, &["runs".to_string()]]
            .concat()
            .join(" "))
    }

    pub fn read(path: &str) -> Option<(std::fs::File, Reading)> {
        page::run_script(path);
        Some((std::fs::File::open("/printed").ok()?, Reading))
    }
}

pub mod setup {
    pub fn ensure(_config: &crate::config::Config) {}
}

pub mod switcher {
    use super::*;
    use crate::plugins::windows::Open;

    /// Samples too: the app of each, and its title.
    pub fn list() -> Vec<Open> {
        let apps = apps::list();
        let icon = |name: &str| apps.iter().find(|a| *a.name == *name)?.icon.clone();
        let windows = sample("/windows").into_iter();
        windows
            .map(|w| Open {
                id: w[1].clone(),
                title: w[1].clone(),
                app: w[0].clone(),
                icon: icon(&w[0]),
            })
            .collect()
    }

    pub fn focus(id: &str) -> bool {
        say(&format!("“{id}” comes to the front"))
    }
}

pub mod system {
    use crate::plugins::system::Command;

    pub fn run(command: Command) -> bool {
        super::say(match command {
            Command::Lock => "the screen locks",
            Command::Sleep => "the computer sleeps",
            Command::LogOut => "you are logged out",
            Command::Restart => "the computer restarts",
            Command::ShutDown => "the computer shuts down",
            Command::EmptyTrash => "the trash is emptied",
        })
    }
}
