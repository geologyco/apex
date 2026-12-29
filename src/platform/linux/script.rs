//! Running scripts on Linux with the program that runs them, chosen by their
//! extension, so that one needs neither a `#!` line nor to be executable.
//!
//! A script runs from its own folder, by default with no window and no
//! input. A quicklink can ask for a terminal (`window = 'keep'` or
//! `'close'`).

use std::io::PipeReader;
use std::process::{Child, Command, Stdio};

pub use crate::config::Window;
use crate::launch;

fn interpreter(path: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    match ext.to_ascii_lowercase().as_str() {
        "sh" => Some("bash"),
        "py" | "pyw" => Some("python3"),
        "ps1" => Some("pwsh"),
        _ => None,
    }
}

/// Whether `path` names a script apex runs, by its extension.
pub fn is_script(path: &str) -> bool {
    interpreter(path).is_some()
}

/// Run the script at `path` with `args`, as `window` says, and with `admin`
/// as the administrator, once a password prompt has been answered. Returns
/// whether it started.
pub fn run(path: &str, args: &[String], window: Window, admin: bool) -> bool {
    // The interpreter would be the one to miss the script, out of sight.
    let there = std::path::Path::new(path).is_file();
    match interpreter(path).filter(|i| there && launch::installed(i)) {
        Some(program) => launch::start(
            &command(program, path, args, window, admin),
            launch::folder(path),
        ),
        None => {
            crate::dlog!("script: cannot run {path}");
            false
        }
    }
}

/// A script that is running for what it prints. Dropping this ends it.
pub struct Reading(Child);

impl Drop for Reading {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Run the script at `path` out of sight, for what it prints.
pub fn read(path: &str) -> Option<(PipeReader, Reading)> {
    let program = interpreter(path).filter(|i| launch::installed(i))?;
    let argv = command(program, path, &[], Window::Hidden, false);
    let (printed, out) = std::io::pipe().ok()?;
    let child = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(launch::folder(path))
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    Some((printed, Reading(child)))
}

fn command(program: &str, path: &str, args: &[String], window: Window, admin: bool) -> Vec<String> {
    let before = match window {
        // The words travel as "$@", so nothing in them is read as shell.
        Window::Keep => vec!["sh", "-c", r#""$@"; exec "${SHELL:-sh}""#, "sh"],
        _ => vec![],
    };
    let admin: &[_] = if admin {
        &["pkexec", "--keep-cwd"]
    } else {
        &[]
    };
    let options: &[_] = if program == "pwsh" {
        &["-NoProfile", "-File"]
    } else {
        &[]
    };
    let argv = before
        .into_iter()
        .chain(admin.iter().copied())
        .chain([program])
        .chain(options.iter().copied())
        .chain([path])
        .chain(args.iter().map(String::as_str))
        .map(str::to_string)
        .collect();
    match window {
        Window::Hidden => argv,
        Window::Keep | Window::Close => launch::in_terminal(argv),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_known_by_their_extension() {
        for path in ["/x/a.sh", "/x/B.PY", "~/x/c d.ps1", "gui.pyw"] {
            assert!(is_script(path), "{path}");
        }
        for path in ["/x/app", "/x.sh/folder", "/x/run.bat", "/x/.sh", ""] {
            assert!(!is_script(path), "{path}");
        }
    }

    #[test]
    fn arguments_stay_whole_and_out_of_the_shell() {
        let args = ["a b".to_string(), "$(rm x)".to_string()];
        let run = |window, admin| command("bash", "/s/my script.sh", &args, window, admin);
        assert_eq!(
            run(Window::Hidden, false),
            ["bash", "/s/my script.sh", "a b", "$(rm x)"]
        );
        assert_eq!(
            run(Window::Hidden, true)[..3],
            ["pkexec", "--keep-cwd", "bash"]
        );
        // In a terminal, the shell that stays open gets them as arguments.
        let kept = run(Window::Keep, false);
        if !kept.is_empty() {
            let tail = &kept[kept.len() - 8..];
            assert_eq!(tail[..2], ["sh", "-c"]);
            assert_eq!(tail[4..], ["bash", "/s/my script.sh", "a b", "$(rm x)"]);
        }
    }
}
