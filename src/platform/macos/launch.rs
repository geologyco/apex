//! Opening things on macOS, and what terminals and passwords need there.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;

use crate::config::Window;
pub use crate::platform::unix::launch::{folder, installed, start};

/// What [`reveal`] is called in the actions panel.
pub const REVEAL_LABEL: &str = "Show in Finder";

/// What a double click in Finder does, for programs.
const OPEN: &str = "/usr/bin/open";

fn argv<const N: usize>(words: [&str; N]) -> Vec<String> {
    words.map(str::to_string).into()
}

/// Open a link, file or folder with whatever handles it, or with `program`:
/// one to run, or the name or path of an app.
pub fn open(target: &str, program: Option<&str>) -> bool {
    let Some(program) = program.map(crate::config::expand_path) else {
        return start(&argv([OPEN, target]), "");
    };
    if installed(&program) {
        return start(&argv([&program, target]), "");
    }
    // Asked for one that is not there, it would only say so to nobody.
    app_path(&program).is_some_and(|app| start(&argv([OPEN, "-a", &app, target]), ""))
}

/// Where the app of this name or path is.
fn app_path(name: &str) -> Option<String> {
    let name = NSString::from_str(name);
    // The one there is to go by what people call an app.
    #[allow(deprecated)]
    let path = NSWorkspace::sharedWorkspace().fullPathForApplication(&name);
    path.map(|path| path.to_string())
}

/// Show where a file is, with it selected.
pub fn reveal(path: &str) -> bool {
    start(&argv([OPEN, "-R", path]), "")
}

/// `argv` as the administrator, once a password prompt has been answered: in
/// a terminal that is `sudo`'s, and out of sight the system's own.
pub fn as_admin(argv: Vec<String>, window: Window) -> Vec<String> {
    // It starts in the folder this runs in, but what it then runs as the
    // administrator does not.
    const PROMPT: &str = r#"on run argv
set run_this to "cd " & quoted form of (do shell script "pwd") & " &&"
repeat with word_ in argv
set run_this to run_this & " " & quoted form of word_
end repeat
do shell script run_this with administrator privileges
end run"#;
    let before = match window {
        Window::Hidden => ["/usr/bin/osascript", "-e", PROMPT].as_slice(),
        Window::Keep | Window::Close => &["sudo"],
    };
    let before = before.iter().map(|word| word.to_string());
    before.chain(argv).collect()
}

/// `argv` in a window of the terminal that opens `.command` files, Terminal
/// unless the user has another. It takes nothing but a file to run, so it gets
/// one, which removes itself.
pub fn in_terminal(argv: Vec<String>) -> Vec<String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Relaxed);
    // Only the user's own programs can write there.
    let file = std::env::temp_dir().join(format!("apex-{}-{count}.command", std::process::id()));
    let text = format!("#!/bin/sh\nrm -f \"$0\"\nclear\nexec {}\n", quoted(&argv));
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o700)
        .open(&file)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    match written {
        Ok(()) => vec![OPEN.to_string(), file.to_string_lossy().into_owned()],
        Err(e) => {
            crate::dlog!("launch: could not write {}: {e}", file.display());
            Vec::new()
        }
    }
}

/// These words as a shell has to be given them.
fn quoted(argv: &[String]) -> String {
    let quoted: Vec<String> = argv
        .iter()
        .map(|word| format!("'{}'", word.replace('\'', r"'\''")))
        .collect();
    quoted.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn words_reach_a_shell_as_they_are() {
        let words = ["a b", "$(rm x)", "it's", "\"", "*", "", "a\nb"].map(str::to_string);
        let script = format!("printf '%s|' {}", quoted(&words));
        let out = Command::new("sh").args(["-c", &script]).output().unwrap();
        let wanted = format!("{}|", words.join("|"));
        assert_eq!(String::from_utf8(out.stdout).unwrap(), wanted);
    }

    #[test]
    fn a_file_for_the_terminal_runs_and_is_gone() {
        let argv = in_terminal(["echo", "it's done"].map(str::to_string).into());
        assert_eq!(argv[0], OPEN);
        let out = Command::new(&argv[1]).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(said.ends_with("it's done\n"), "{said:?}");
        assert!(!std::path::Path::new(&argv[1]).exists());
    }

    #[test]
    fn apps_are_found_by_name_and_by_path() {
        let safari = app_path("Safari").unwrap();
        assert!(safari.ends_with("Safari.app"), "{safari}");
        let finder = "/System/Library/CoreServices/Finder.app";
        assert_eq!(app_path(finder).as_deref(), Some(finder));
        assert_eq!(app_path("No Such App"), None);
        assert!(!open("https://example.com", Some("No Such App")));
    }

    #[test]
    fn the_prompt_for_a_password_is_a_script_that_compiles() {
        let argv = as_admin(vec!["true".to_string()], Window::Hidden);
        let to = std::env::temp_dir().join(format!("apex-prompt-{}.scpt", std::process::id()));
        let out = Command::new("/usr/bin/osacompile")
            .arg("-o")
            .arg(&to)
            .args(&argv[1..3])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        std::fs::remove_file(to).unwrap();
    }
}
