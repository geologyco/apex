//! Starting things on Linux, each on its own so that it outlives apex.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// What [`reveal`] is called in the actions panel.
pub const REVEAL_LABEL: &str = "Show in File Manager";

/// Whether `program`, a path or a name on `PATH`, is there to run.
pub fn installed(program: &str) -> bool {
    let runs = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return runs(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| runs(&dir.join(program))))
}

/// The folder a file is in.
pub fn folder(path: &str) -> &str {
    path.rsplit_once('/')
        .map_or("", |(dir, _)| if dir.is_empty() { "/" } else { dir })
}

/// Start a program with its arguments in `dir`, or in the home folder when
/// that is empty. It gets no input, which nobody could type.
///
/// `setsid -f` hands it to init and ends at once, saying nothing of a
/// program that is not there, so that is checked first.
pub fn start(argv: &[String], dir: &str) -> bool {
    let Some(program) = argv.first().filter(|p| installed(p)) else {
        crate::dlog!("launch: nothing to run for {argv:?}");
        return false;
    };
    let dir = if dir.is_empty() { "~" } else { dir };
    let started = Command::new("setsid")
        .arg("-f")
        .args(argv)
        .current_dir(crate::config::expand_home(dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    crate::dlog!("launch: {program}: {started:?}");
    started.is_ok_and(|s| s.success())
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_a_path_or_a_name_that_can_run() {
        assert!(installed("sh"));
        assert!(installed("/bin/sh"));
        assert!(!installed("no-such-program-here"));
        // There, but nothing to run.
        assert!(!installed("/etc/passwd"));
        assert!(!installed("/usr"));
        assert!(!installed(""));
    }

    #[test]
    fn folders_of_files() {
        assert_eq!(folder("/a/b/c.sh"), "/a/b");
        assert_eq!(folder("/c.sh"), "/");
        assert_eq!(folder("c.sh"), "");
    }

    #[test]
    fn what_is_not_there_is_not_started() {
        assert!(!start(&[], ""));
        assert!(!start(&["no-such-program-here".to_string()], ""));
        assert!(start(&["true".to_string()], ""));
        assert!(!start(&["true".to_string()], "/no/such/folder"));
    }
}
