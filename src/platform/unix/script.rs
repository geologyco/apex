//! Running scripts with the program that runs them, chosen by their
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
    let options: &[_] = if program == "pwsh" {
        &["-NoProfile", "-File"]
    } else {
        &[]
    };
    let mut argv: Vec<String> = std::iter::once(program)
        .chain(options.iter().copied())
        .chain([path])
        .chain(args.iter().map(String::as_str))
        .map(str::to_string)
        .collect();
    if admin {
        argv = launch::as_admin(argv, window);
    }
    let shell = |then| from_folder(launch::folder(path), argv.clone(), then);
    match window {
        Window::Hidden => argv,
        Window::Keep => launch::in_terminal(shell(r#"; exec "${SHELL:-sh}""#)),
        Window::Close => launch::in_terminal(shell("")),
    }
}

/// A shell that runs `argv` in `dir`, where a terminal need not start, and
/// does `then` after that. The words travel as "$@", so nothing in them is
/// read as shell.
fn from_folder(dir: &str, argv: Vec<String>, then: &str) -> Vec<String> {
    let run = format!(r#"cd "$0"; "$@"{then}"#);
    let shell = ["sh".to_string(), "-c".to_string(), run, dir.to_string()];
    shell.into_iter().chain(argv).collect()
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
        let plain = ["bash", "/s/my script.sh", "a b", "$(rm x)"].map(str::to_string);
        assert_eq!(run(Window::Hidden, false), plain);
        let admin = run(Window::Hidden, true);
        assert!(admin.len() > plain.len() && admin.ends_with(&plain));

        let argv = ["printf", "%s|", "a b", "$(rm x)", "it's"].map(str::to_string);
        let shell = from_folder("/usr", argv.to_vec(), "; pwd");
        let out = Command::new(&shell[0]).args(&shell[1..]).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "a b|$(rm x)|it's|/usr\n"
        );
    }
}
