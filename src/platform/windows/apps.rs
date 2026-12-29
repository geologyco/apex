//! The applications on this machine, as the Start menu has them: listing the
//! shell's AppsFolder, and starting what it lists.
//!
//! An entry's id is its AppsFolder parsing name. Desktop and source-folder
//! entries carry a path; packaged apps carry an AppUserModelID that names no
//! file. The distinction decides how to launch, where to reveal, and whether
//! elevating is even possible.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::System::Com::{
    COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::w;

use crate::appindex::IndexedApp;
use crate::icon;

/// What counts as launchable in a user-added source folder: programs,
/// shortcuts, and every kind of script apex runs (`crate::script`).
const SOURCE_EXTENSIONS: [&str; 8] = ["exe", "lnk", "bat", "cmd", "ps1", "sh", "py", "pyw"];

/// Whether a file in a source folder is one to list.
pub fn is_launchable(path: &Path) -> bool {
    let is_known = |ext: &str| {
        SOURCE_EXTENSIONS
            .iter()
            .any(|w| ext.eq_ignore_ascii_case(w))
    };
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(is_known)
        && path.is_file()
}

/// Every app, in the shell's own order. Loads the shell and imaging DLLs for
/// good, so only the index helper calls it (see [`crate::appindex`]).
pub fn list() -> Vec<IndexedApp> {
    let mut apps = Vec::new();
    unsafe {
        // MTA: this process never pumps messages, and STA COM without a pump
        // can deadlock inside shell calls (icon extraction did exactly that).
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE);
        if let Err(e) = enum_apps_folder(&mut apps) {
            crate::dlog!("apps: AppsFolder enumeration failed: {e}");
        }
    }
    apps
}

unsafe fn enum_apps_folder(out: &mut Vec<IndexedApp>) -> windows::core::Result<()> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut batch: [Option<IShellItem>; 16] = Default::default();
            let mut fetched = 0u32;
            let _ = items.Next(&mut batch, Some(&mut fetched));
            if fetched == 0 {
                break;
            }
            for item in batch.iter().take(fetched as usize).flatten() {
                let Ok(name) = display_name(item, SIGDN_NORMALDISPLAY) else {
                    continue;
                };
                let Ok(app_id) = display_name(item, SIGDN_PARENTRELATIVEPARSING) else {
                    continue;
                };
                if name.is_empty() || app_id.is_empty() {
                    continue;
                }
                out.push(IndexedApp {
                    name: name.into(),
                    app_id: app_id.into(),
                    icon: icon::from_shell_item(item).map(Arc::new),
                });
            }
        }
        Ok(())
    }
}

unsafe fn display_name(item: &IShellItem, kind: SIGDN) -> windows::core::Result<String> {
    unsafe {
        let pw = item.GetDisplayName(kind)?;
        let s = pw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(pw.0 as *const _));
        Ok(s)
    }
}

/// The folders that change when an app comes or goes: those of the Start
/// menu, and the one with a folder for each packaged app.
pub fn folders() -> Vec<PathBuf> {
    let menu = r"Microsoft\Windows\Start Menu\Programs";
    [
        ("APPDATA", menu),
        ("ProgramData", menu),
        ("LOCALAPPDATA", "Packages"),
    ]
    .into_iter()
    .filter_map(|(base, folder)| Some(Path::new(&std::env::var_os(base)?).join(folder)))
    .collect()
}

/// Whether an entry resolves to a real file, rather than an
/// AppUserModelID.
fn is_file_entry(app_id: &str) -> bool {
    Path::new(app_id).is_file()
}

/// The file an entry came from, if it is one that came from a file.
pub fn file(app_id: &str) -> Option<String> {
    is_file_entry(app_id).then(|| app_id.to_string())
}

/// Whether an entry can be run as administrator. Packaged (Store) apps
/// cannot: they run in their container, so offering an action that silently
/// does nothing would be worse than not offering it. Their AppUserModelID is
/// `PackageFamilyName!ApplicationId`, and the `!` never appears in a desktop
/// app's id or in a path.
pub fn can_elevate(app_id: &str) -> bool {
    !app_id.contains('!')
}

/// What the shell is asked to open for an entry: the file itself for a
/// source-folder entry, otherwise the app by its AppsFolder parsing name.
fn target(app_id: &str) -> String {
    if is_file_entry(app_id) {
        app_id.to_string()
    } else {
        format!("shell:AppsFolder\\{app_id}")
    }
}

/// Start an entry. Returns true on success. Goes through [`crate::launch`],
/// which has Explorer start it so it runs unelevated even though apex is
/// elevated.
pub fn launch(app_id: &str) -> bool {
    crate::launch::open(&target(app_id), None)
}

/// [`launch`], as administrator. False too when the UAC prompt (unelevated
/// builds) is declined.
pub fn launch_as_admin(app_id: &str) -> bool {
    crate::launch::open_as_admin(&target(app_id))
}

/// Show in Explorer where an entry came from.
///
/// Desktop apps carry a real filesystem path as their AppsFolder parsing
/// name, so the file gets selected in its folder. Packaged apps only have an
/// AppUserModelID and no file to point at, so fall back to the shell's
/// Applications folder - the very list apex indexes.
pub fn reveal(app_id: &str) -> bool {
    if is_file_entry(app_id) {
        return crate::launch::reveal(app_id);
    }
    unsafe {
        let inst = ShellExecuteW(
            None,
            w!("open"),
            w!("shell:AppsFolder"),
            None,
            None,
            SW_SHOWNORMAL,
        );
        let ok = inst.0 as isize > 32;
        if !ok {
            crate::dlog!("apps: failed to reveal {app_id}");
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_apps_are_told_apart_by_their_id() {
        assert!(!can_elevate("Microsoft.Windows.Photos_8wekyb3d8bbwe!App"));
        assert!(can_elevate(
            "Microsoft.AutoGenerated.{8B52E8B4-5A5A-4E1B-9D7C-8A3D3E6C1F9A}"
        ));
        assert!(can_elevate("Microsoft.VisualStudioCode"));
        assert!(can_elevate(r"D:\Tools\x.exe"));
    }

    #[test]
    fn launch_target_is_the_file_or_the_apps_folder_item() {
        // No such file: opened by its AppsFolder parsing name.
        assert_eq!(
            target("Microsoft.VisualStudioCode"),
            r"shell:AppsFolder\Microsoft.VisualStudioCode"
        );
        assert_eq!(
            target(r"Q:\no\such\file.exe"),
            r"shell:AppsFolder\Q:\no\such\file.exe"
        );
    }

    /// Which step loads the imaging and shell DLLs - the measurement the
    /// helper process exists for. Run by hand:
    ///
    /// `cargo test -- --ignored which_step_loads_shell_dlls --nocapture`
    #[test]
    #[ignore]
    fn which_step_loads_shell_dlls() {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::System::ProcessStatus::{
            K32EnumProcessModules, K32GetModuleFileNameExW, K32GetProcessMemoryInfo,
            PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;

        fn modules() -> Vec<String> {
            unsafe {
                let proc = GetCurrentProcess();
                let mut mods = vec![HMODULE::default(); 512];
                let mut needed = 0u32;
                let _ = K32EnumProcessModules(
                    proc,
                    mods.as_mut_ptr(),
                    (mods.len() * size_of::<HMODULE>()) as u32,
                    &mut needed,
                );
                let n = (needed as usize / size_of::<HMODULE>()).min(mods.len());
                let mut out: Vec<String> = mods[..n]
                    .iter()
                    .map(|m| {
                        let mut buf = [0u16; 520];
                        let len = K32GetModuleFileNameExW(Some(proc), Some(*m), &mut buf) as usize;
                        let full = String::from_utf16_lossy(&buf[..len]);
                        full.rsplit('\\').next().unwrap_or(&full).to_lowercase()
                    })
                    .collect();
                out.sort();
                out
            }
        }
        fn private_mb() -> f64 {
            unsafe {
                let mut c = PROCESS_MEMORY_COUNTERS_EX {
                    cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    ..Default::default()
                };
                let _ = K32GetProcessMemoryInfo(
                    GetCurrentProcess(),
                    &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                    c.cb,
                );
                c.PrivateUsage as f64 / 1e6
            }
        }
        fn report(stage: &str, before: &[String]) -> Vec<String> {
            let now = modules();
            let added: Vec<&String> = now.iter().filter(|m| !before.contains(m)).collect();
            eprintln!(
                "== {stage}: {} modules, {:.1} MB private, added {:?}",
                now.len(),
                private_mb(),
                added
            );
            now
        }

        let m0 = report("start", &[]);
        let loaded = crate::appindex::load();
        let m1 = report(
            &format!("after load() ({} apps)", loaded.map_or(0, |i| i.apps.len())),
            &m0,
        );
        let m2 = report(&format!("after enumerating {} apps", list().len()), &m1);
        let _ = icon::stock(crate::plugin::Stock::Application);
        report("after icon::stock", &m2);
    }
}
