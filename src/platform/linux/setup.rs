//! Starting with the desktop, as `[general] start_on_startup` says, and what
//! the desktop itself is set to.

use std::path::PathBuf;
use std::process::Command;

use crate::config::{self, Config};

/// In the file apex writes, so that it only ever removes its own.
const MARK: &str = "# Kept by apex, for start_on_startup in its config.toml.";

/// Make the entry that starts apex at login match the config. Desktops go by
/// it; a bare compositor starts what its own config says.
pub fn ensure(config: &Config) {
    let Some(path) = autostart_file() else { return };
    let old = std::fs::read_to_string(&path).ok();
    if config.start_on_startup() {
        let Ok(exe) = own_path() else { return };
        let new = format!(
            "{MARK}\n[Desktop Entry]\nType=Application\nName=Apex\nExec=\"{exe}\" daemon\n"
        );
        if old.is_none_or(|old| old != new)
            && let Err(e) = config::write_file(&path, new.as_bytes())
        {
            crate::dlog!("setup: could not write {}: {e}", path.display());
        }
    } else if old.is_some_and(|old| old.starts_with(MARK)) {
        let _ = std::fs::remove_file(&path);
    }
}

/// Where apex is installed. Linux adds a word to the path of a program whose
/// file an update has replaced, and it is the new one that is wanted.
pub fn own_path() -> std::io::Result<String> {
    let path = std::env::current_exe()?;
    let path = path.to_string_lossy();
    Ok(path.strip_suffix(" (deleted)").unwrap_or(&path).to_string())
}

/// `autostart/apex.desktop`, beside apex's own config folder.
fn autostart_file() -> Option<PathBuf> {
    let base = config::config_path()?.ancestors().nth(2)?.to_path_buf();
    Some(base.join("autostart/apex.desktop"))
}

/// One of the desktop's own settings, where it has them: GNOME's, which most
/// others and the tools that change themes keep to as well.
pub fn desktop_setting(key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let value = String::from_utf8(out.stdout).ok()?;
    Some(value.trim().trim_matches('\'').to_string())
}
