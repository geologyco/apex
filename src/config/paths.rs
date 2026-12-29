//! Where things are: paths as the config spells them, and apex's own folders.

use super::*;

/// A folder or file path from the config, ready to use: `~` and `%NAME%`
/// expanded, and the separators this system's.
pub fn expand_path(path: &str) -> String {
    let path = expand_env(&expand_home(path.trim()));
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.replace('\\', "/")
    }
}

/// A `[sources]` folder, ready to use. Its separators stay as written: the
/// paths of what is in it, which history and aliases key on, begin with it.
pub fn source_dir(path: &str) -> String {
    expand_env(&expand_home(path))
}

/// Whether two paths name the same file, as far as spelling goes: Windows and
/// macOS take no notice of case.
pub fn same_path(a: &str, b: &str) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// `text` with a leading `~` - alone, or before a `\` or `/` - replaced by
/// the user's home folder.
pub fn expand_home(text: &str) -> String {
    match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['\\', '/']) => {
            match std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
                Ok(home) => format!("{home}{rest}"),
                Err(_) => text.to_string(),
            }
        }
        _ => text.to_string(),
    }
}

/// `text` with each `%NAME%` replaced by that environment variable. One that
/// is not set is left as written, as Windows itself leaves it.
pub fn expand_env(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            rest = &rest[start..];
            break;
        };
        let name = &after[..end];
        match std::env::var(name).ok().filter(|_| !name.is_empty()) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[start..start + end + 2]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

pub fn config_path() -> Option<PathBuf> {
    Some(base_dir("APPDATA", "XDG_CONFIG_HOME", ".config")?.join("config.toml"))
}

/// The folder for what apex keeps for itself on this machine: the launch
/// history and the application index.
pub fn state_dir() -> Option<PathBuf> {
    base_dir("LOCALAPPDATA", "XDG_STATE_HOME", ".local/state")
}

/// Apex's folder in one of the system's base folders: the Windows variable
/// that names it, or the XDG one with its default under the home folder.
pub(super) fn base_dir(windows: &str, xdg: &str, fallback: &str) -> Option<PathBuf> {
    // The tests leave the ones of whoever runs them alone, and each other's.
    if cfg!(test) {
        let test = std::thread::current().name()?.replace("::", "-");
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-home");
        return Some(target.join(test).join(windows));
    }
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os(windows)?)
    } else {
        // The spec has a relative path ignored.
        std::env::var_os(xdg)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(fallback)))?
    };
    Some(base.join("apex"))
}
