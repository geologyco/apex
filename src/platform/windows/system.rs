//! Locking, sleeping and the like on Windows.

use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, ExitWindowsEx, LockWorkStation, SHUTDOWN_REASON,
};
use windows::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
};
use windows::core::PCWSTR;

use crate::launch::{self, Show};
use crate::plugins::system::Command;
use crate::script::system32;

/// Have the machine do this. Returns whether it is about to.
pub fn run(command: Command) -> bool {
    let shutdown = |how| launch::start(&system32("shutdown.exe"), how, "", Show::Hidden);
    match command {
        Command::Lock => unsafe { LockWorkStation() }.is_ok(),
        // It returns when the machine has woken up again.
        Command::Sleep => {
            std::thread::spawn(|| unsafe { SetSuspendState(false, true, true) });
            true
        }
        Command::LogOut => unsafe { ExitWindowsEx(EWX_LOGOFF, SHUTDOWN_REASON(0)) }.is_ok(),
        Command::Restart => shutdown("/r /t 0"),
        // Hybrid is what the Start menu does, for a fast start.
        Command::ShutDown => shutdown("/s /hybrid /t 0"),
        // Apex has asked already. A full one takes a while.
        Command::EmptyTrash => {
            let quiet = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
            std::thread::spawn(move || unsafe {
                SHEmptyRecycleBinW(None, PCWSTR::null(), quiet).is_ok()
            });
            true
        }
    }
}
