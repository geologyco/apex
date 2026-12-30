// No console window in release; keep one in debug for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// What only the window of a real system needs is still compiled for the page.
#![cfg_attr(target_family = "wasm", allow(dead_code))]

/// Debug-only logging to stderr; compiled out entirely in release
/// (arguments are still name-checked so builds stay warning-free).
#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {{
        #[cfg(debug_assertions)]
        eprintln!("[Apex] {}", format!($($arg)*));
        #[cfg(not(debug_assertions))]
        {
            let _ = format_args!($($arg)*);
        }
    }};
}

mod app;
mod appindex;
#[cfg(test)]
mod bench;
mod config;
mod editor;
mod favicons;
mod frecency;
mod fuzzy;
mod glyphs;
mod platform;
mod plugin;
mod plugins;
mod scene;

// Named here so that the rest reads `crate::launch`, whatever the system.
use platform::{apps, canvas, icon, launch, script, setup, switcher, system, window};

fn main() {
    // A helper is this same exe: it builds the application index or fetches
    // the icons of websites and exits, keeping the libraries that takes out
    // of the launcher. Decided before anything else so a helper never touches
    // the single-instance check, setup, or a window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some(appindex::HELPER_FLAG) => return appindex::helper_main(),
        Some(favicons::HELPER_FLAG) => return favicons::helper_main(&args[1..]),
        _ => {}
    }
    let config = config::Config::load();
    if let Err(err) = window::run(&config) {
        fatal(&format!("Apex failed to start:\n{err}"));
    }
}

#[cfg(not(windows))]
fn fatal(msg: &str) {
    eprintln!("{msg}");
    std::process::exit(1);
}

#[cfg(windows)]
fn fatal(msg: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::{HSTRING, w};
    unsafe {
        MessageBoxW(None, &HSTRING::from(msg), w!("Apex"), MB_OK | MB_ICONERROR);
    }
}
