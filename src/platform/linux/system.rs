//! Locking, sleeping and the like, through the programs that do it on every
//! desktop: systemd's, and GLib's for the trash.

use crate::launch::{installed, start};
use crate::plugins::system::Command;

/// Have the machine do this. Returns whether what does it is there.
pub fn run(command: Command) -> bool {
    let argv: &[&str] = match command {
        Command::Lock => return lock(),
        Command::Sleep => &["systemctl", "suspend"],
        Command::LogOut => return log_out(),
        Command::Restart => &["systemctl", "reboot"],
        Command::ShutDown => &["systemctl", "poweroff"],
        Command::EmptyTrash => &["gio", "trash", "--empty"],
    };
    begin(argv)
}

fn begin(argv: &[&str]) -> bool {
    let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
    start(&argv, "")
}

/// Desktops lock when they are told that the session is to be. A bare
/// compositor has a program for it instead, which need not be listening.
fn lock() -> bool {
    let lockers = ["hyprlock", "swaylock", "gtklock", "waylock"];
    match lockers.into_iter().find(|l| installed(l)) {
        Some(locker) if !is_desktop() => begin(&[locker]),
        _ => begin(&["loginctl", "lock-session"]),
    }
}

/// The compositor's own way out lets programs save what they have.
fn log_out() -> bool {
    let set = |name| std::env::var_os(name).is_some();
    if set("HYPRLAND_INSTANCE_SIGNATURE") {
        // One with a config in Lua only knows the second.
        let exit = "hyprctl dispatch exit || hyprctl dispatch 'hl.dsp.exit()'";
        begin(&["sh", "-c", exit])
    } else if set("SWAYSOCK") {
        begin(&["swaymsg", "exit"])
    } else if set("NIRI_SOCKET") {
        begin(&["niri", "msg", "action", "quit", "--skip-confirmation"])
    } else {
        // Of the session that apex is in, without having to name it.
        begin(&["loginctl", "terminate-session", ""])
    }
}

fn is_desktop() -> bool {
    let name = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    ["KDE", "GNOME", "COSMIC"].iter().any(|d| name.contains(d))
}
