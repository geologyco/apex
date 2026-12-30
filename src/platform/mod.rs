//! What each system does its own way.
//!
//! One folder per system, each with the same modules offering the same names;
//! the build takes the one it is for, so there is nothing to look up at run
//! time. Everything outside this folder is portable and says nothing of
//! systems. `docs/ARCHITECTURE.md` lists what a new one has to provide.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use self::macos::*;

#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
pub use self::web::*;

#[cfg(not(any(windows, target_os = "macos", target_family = "wasm")))]
mod linux;
#[cfg(not(any(windows, target_os = "macos", target_family = "wasm")))]
pub use self::linux::*;

#[cfg(not(any(windows, target_family = "wasm")))]
mod unix;

/// Do something slow without the window having to wait. A web page has but one
/// thread, and nothing slow to do.
pub fn aside(work: impl FnOnce() + Send + 'static) {
    #[cfg(target_family = "wasm")]
    work();
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(work);
}
