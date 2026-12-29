//! The applications on this Mac: the bundles in the folders that Launchpad
//! and Finder have them in, and starting one.
//!
//! An entry's id is its path, whether that is a bundle or a program in a
//! source folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use objc2::rc::autoreleasepool;
use objc2_foundation::{NSFileManager, NSString};

use crate::appindex::IndexedApp;
use crate::icon;
use crate::launch;

/// The one app that is not in any of the folders.
const FINDER: &str = "/System/Library/CoreServices/Finder.app";

/// The folders that change when an app comes or goes: those that hold apps,
/// and the ones directly in them, like Utilities.
pub fn folders() -> Vec<PathBuf> {
    let own = crate::config::expand_home("~/Applications");
    let roots = [
        "/Applications",
        "/System/Applications",
        "/System/Library/CoreServices/Applications",
        &own,
    ];
    let mut folders: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
    for root in roots {
        folders.extend(inside(Path::new(root)).filter(|p| !is_bundle(p) && p.is_dir()));
    }
    folders
}

/// What is directly in a folder, but for what is hidden.
fn inside(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .map(|file| file.path())
        .filter(|path| !is_hidden(path))
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

/// Whether this is an app, which is a folder by itself.
fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "app") && path.is_dir()
}

/// Every app, with its icon.
pub fn list() -> Vec<IndexedApp> {
    let files = NSFileManager::defaultManager();
    let folders = folders();
    let bundles = folders.iter().flat_map(|dir| inside(dir));
    bundles
        .chain([FINDER.into()])
        .filter(|path| is_bundle(path))
        .filter_map(|path| {
            let path = path.to_str()?;
            // As Finder shows it, in the user's own language.
            let name = autoreleasepool(|_| {
                let name = files.displayNameAtPath(&NSString::from_str(path));
                name.to_string()
            });
            Some(IndexedApp {
                name: name.strip_suffix(".app").unwrap_or(&name).into(),
                app_id: path.into(),
                icon: icon::from_path(path).map(Arc::new),
            })
        })
        .collect()
}

/// Whether what is in a source folder is to be listed: an app, a program or a
/// script.
pub fn is_launchable(path: &Path) -> bool {
    let runs = |p: &str| crate::script::is_script(p) || launch::installed(p);
    !is_hidden(path) && (is_bundle(path) || path.is_file() && path.to_str().is_some_and(runs))
}

/// Start an entry. Returns true on success.
pub fn launch(app_id: &str) -> bool {
    if is_bundle(Path::new(app_id)) {
        return launch::open(app_id, None);
    }
    launch::start(&[app_id.to_string()], launch::folder(app_id))
}

/// Mac apps ask for the administrator's rights themselves when they need
/// them.
pub fn can_elevate(_app_id: &str) -> bool {
    false
}

pub fn launch_as_admin(_app_id: &str) -> bool {
    false
}

/// The file an entry came from.
pub fn file(app_id: &str) -> Option<String> {
    Some(app_id.to_string())
}

/// Show where an entry came from.
pub fn reveal(app_id: &str) -> bool {
    launch::reveal(app_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_of_every_mac_are_listed_by_their_names() {
        let apps = list();
        for name in ["Finder", "Safari", "System Settings", "Terminal"] {
            let app = apps.iter().find(|a| *a.name == *name);
            let app = app.unwrap_or_else(|| panic!("there is no {name}"));
            assert!(is_bundle(Path::new(&*app.app_id)), "{}", app.app_id);
            assert!(app.icon.is_some(), "{name}");
        }
        assert!(apps.iter().all(|a| !a.name.is_empty()));
    }

    #[test]
    fn a_source_folder_lists_apps_programs_and_scripts() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/launchable-test");
        std::fs::create_dir_all(dir.join("One.app")).unwrap();
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        for file in ["run.sh", "notes.txt", ".hidden.sh"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        let listed = |name: &str| is_launchable(&dir.join(name));
        assert!(listed("One.app") && listed("run.sh"));
        assert!(!listed("folder") && !listed("notes.txt") && !listed(".hidden.sh"));
        assert!(is_launchable(Path::new("/bin/ls")));
    }
}
