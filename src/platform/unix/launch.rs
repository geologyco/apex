//! Starting programs, each on its own so that it outlives apex.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// What hands a program to init and ends at once. A Mac has no `setsid`.
const DETACH: &[&str] = if cfg!(target_os = "macos") {
    &["/bin/sh", "-c", r#""$@" &"#, "sh"]
} else {
    &["setsid", "-f"]
};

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
/// What [`DETACH`] runs says nothing of a program that is not there, so that
/// is checked first.
pub fn start(argv: &[String], dir: &str) -> bool {
    let Some(program) = argv.first().filter(|p| installed(p)) else {
        crate::dlog!("launch: nothing to run for {argv:?}");
        return false;
    };
    let dir = if dir.is_empty() { "~" } else { dir };
    let started = Command::new(DETACH[0])
        .args(&DETACH[1..])
        .args(argv)
        .current_dir(crate::config::expand_home(dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // When what launchd started ends, so does all that is in its group.
        .process_group(0)
        .status();
    crate::dlog!("launch: {program}: {started:?}");
    started.is_ok_and(|s| s.success())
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
