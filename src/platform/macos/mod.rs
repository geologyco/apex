//! macOS: AppKit, Core Graphics and Core Text.

pub mod apps;
pub mod canvas;
pub mod icon;
pub mod launch;
pub mod setup;
pub mod switcher;
pub mod system;
pub mod window;

pub use super::unix::script;

/// What the icon that apex has among those of the desktop is called there.
pub const TRAY: Option<&str> = Some("Menu Bar Icon");

/// How keys pressed with a letter for a command are written, before that.
pub const CTRL: &str = "\u{2318}";

/// `config.toml` as it is first written: this system's part, and then the one
/// that is the same on all.
pub const DEFAULT_CONFIG: &str = concat!(
    include_str!("config.toml"),
    include_str!("../../config/default.toml")
);

/// The script folders when the file has no `[scripts]` section: the folder
/// dotfiles keeps apex's scripts in, so every machine sharing that repo gets
/// them without a line of config.
pub const DEFAULT_SCRIPT_FOLDERS: [&str; 1] = ["~/dotfiles/macos/scripts/apex"];
