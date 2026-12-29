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

#[cfg(not(any(windows, target_os = "macos")))]
mod linux;
#[cfg(not(any(windows, target_os = "macos")))]
pub use self::linux::*;

#[cfg(not(windows))]
mod unix;
