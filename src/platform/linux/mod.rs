//! Linux: a Wayland layer surface, Cairo and Pango, `.desktop` entries.

pub mod apps;
pub mod canvas;
pub mod icon;
pub mod launch;
pub mod script;
pub mod setup;
pub mod window;

/// `config.toml` as it is first written.
pub const DEFAULT_CONFIG: &str = include_str!("config.toml");

/// The script folders when the file has no `[scripts]` section: the folder
/// dotfiles keeps apex's scripts in, so every machine sharing that repo gets
/// them without a line of config.
pub const DEFAULT_SCRIPT_FOLDERS: [&str; 1] = ["~/dotfiles/linux/scripts/apex"];
