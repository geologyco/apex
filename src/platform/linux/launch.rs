//! Opening things on Linux, and what terminals and passwords need there.

use crate::config::Window;
pub use crate::platform::unix::launch::{folder, installed, start};

/// What [`reveal`] is called in the actions panel.
pub const REVEAL_LABEL: &str = "Show in File Manager";

/// Open a link, file or folder with whatever handles it, or with `program`:
/// one to run, or the name of an app.
pub fn open(target: &str, program: Option<&str>) -> bool {
    let argv = match program.map(crate::config::expand_path) {
        None => Some(vec!["xdg-open".to_string()]),
        Some(program) if installed(&program) => Some(vec![program]),
        Some(name) => crate::apps::command_of(&name),
    };
    argv.is_some_and(|mut argv| {
        argv.push(target.to_string());
        start(&argv, "")
    })
}

/// Show the folder a file is in.
pub fn reveal(path: &str) -> bool {
    open(folder(path), None)
}

/// `argv` as the administrator, once a password prompt has been answered.
pub fn as_admin(argv: Vec<String>, _window: Window) -> Vec<String> {
    let before = ["pkexec", "--keep-cwd"].map(str::to_string);
    before.into_iter().chain(argv).collect()
}

/// `argv` in a terminal window: the one `$TERMINAL` names, or else the first
/// of these there is. Nothing when there is none.
pub fn in_terminal(argv: Vec<String>) -> Vec<String> {
    let own = std::env::var("TERMINAL").unwrap_or_default();
    let known = [
        own.as_str(),
        "xdg-terminal-exec",
        "ghostty",
        "kitty",
        "alacritty",
        "wezterm",
        "foot",
        "konsole",
        "gnome-terminal",
        "xterm",
    ];
    let Some(terminal) = known.into_iter().find(|t| installed(t)) else {
        return Vec::new();
    };
    // What goes before the command differs.
    let before: &[&str] = match terminal.rsplit('/').next() {
        Some("xdg-terminal-exec" | "kitty" | "foot") => &[],
        Some("wezterm") => &["start", "--"],
        Some("gnome-terminal") => &["--"],
        _ => &["-e"],
    };
    std::iter::once(terminal)
        .chain(before.iter().copied())
        .map(str::to_string)
        .chain(argv)
        .collect()
}
