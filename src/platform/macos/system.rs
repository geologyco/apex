//! Locking, sleeping and the like on macOS, by asking the parts of the system
//! that do it. Its privacy settings have the user allow that once.

use crate::launch::start;
use crate::platform::unix::library::function;
use crate::plugins::system::Command;

/// Have the machine do this. Returns whether it is about to.
pub fn run(command: Command) -> bool {
    match command {
        Command::Lock => lock(),
        Command::Sleep => begin(&["/usr/bin/pmset", "sleepnow"]),
        // The way that does not ask, as apex has already. Programs with
        // something to save still do.
        Command::LogOut => tell("loginwindow", "\u{ab}event aevtrlgo\u{bb}"),
        Command::Restart => tell("System Events", "restart"),
        Command::ShutDown => tell("System Events", "shut down"),
        Command::EmptyTrash => tell("Finder", "empty trash"),
    }
}

fn begin(argv: &[&str]) -> bool {
    let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
    start(&argv, "")
}

fn tell(app: &str, what: &str) -> bool {
    let script = format!("tell application \"{app}\" to {what}");
    begin(&["/usr/bin/osascript", "-e", &script])
}

/// What Control-Command-Q does. There is no other way to do it at once.
fn lock() -> bool {
    const LOGIN: &std::ffi::CStr =
        c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
    type Lock = unsafe extern "C" fn() -> i32;
    match unsafe { function::<Lock>(LOGIN, c"SACLockScreenImmediate") } {
        Some(lock) => unsafe { lock() == 0 },
        // Which locks it too, for whoever has not turned that off.
        None => begin(&["/usr/bin/pmset", "displaysleepnow"]),
    }
}
