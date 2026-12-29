//! The applications on this machine: the `.desktop` entries, as every Linux
//! menu lists them, and starting what they describe.
//!
//! An entry's id is its file's name, `firefox.desktop` - with the folders
//! below `applications` joined on by dashes, as the specification has it -
//! and it is read again to start it, so an update of the app needs no new
//! index. A program in a source folder goes by its full path instead.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::appindex::IndexedApp;
use crate::icon::Themes;
use crate::launch;

/// What a `.desktop` file says, as far as apex needs it.
type Entry = HashMap<String, String>;

/// The base folders of the XDG data path, the user's own first.
pub fn data_dirs() -> Vec<PathBuf> {
    let set = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let own = set("XDG_DATA_HOME").unwrap_or(crate::config::expand_home("~/.local/share"));
    let shared = set("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".to_string());
    std::iter::once(own.as_str())
        .chain(shared.split(':'))
        .filter(|dir| dir.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

/// The folders that change when an app comes or goes.
pub fn folders() -> Vec<PathBuf> {
    let dirs = data_dirs().into_iter();
    dirs.map(|dir| dir.join("applications")).collect()
}

/// Every `.desktop` file, by id. An id found in an earlier folder wins, even
/// when all its file does is hide the app.
fn files() -> Vec<(String, PathBuf)> {
    fn scan(
        dir: &Path,
        prefix: &str,
        seen: &mut HashSet<String>,
        out: &mut Vec<(String, PathBuf)>,
    ) {
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = file.path();
            let id = format!("{prefix}{}", file.file_name().to_string_lossy());
            if !id.ends_with(".desktop") {
                if path.is_dir() {
                    scan(&path, &format!("{id}-"), seen, out);
                }
            } else if seen.insert(id.clone()) {
                out.push((id, path));
            }
        }
    }
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for dir in folders() {
        scan(&dir, "", &mut seen, &mut out);
    }
    out
}

/// The `[Desktop Entry]` group of a `.desktop` file.
fn parse(text: &str) -> Entry {
    text.lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_string(), unescape(value.trim())))
        .collect()
}

/// The escapes any value in a `.desktop` file may use.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            (_, Some('s')) => out.push(' '),
            (_, Some('n')) => out.push('\n'),
            (_, Some('t')) => out.push('\t'),
            (_, Some('r')) => out.push('\r'),
            (_, Some('\\')) => out.push('\\'),
            (_, Some(other)) => out.extend(['\\', other]),
            (c, None) => out.push(c),
        }
    }
    out
}

/// Whether an entry is an app to list on `desktop`, a list as
/// `$XDG_CURRENT_DESKTOP` has it.
fn is_shown(entry: &Entry, desktop: &str) -> bool {
    let get = |key: &str| entry.get(key).map(String::as_str).filter(|v| !v.is_empty());
    let here = |list: &str| {
        list.split(';')
            .any(|d| !d.is_empty() && desktop.split(':').any(|c| c == d))
    };
    get("Type").is_none_or(|t| t == "Application")
        && get("NoDisplay") != Some("true")
        && get("Hidden") != Some("true")
        && get("Name").is_some()
        && get("Exec").is_some()
        && get("OnlyShowIn").is_none_or(here)
        && !get("NotShowIn").is_some_and(here)
        && get("TryExec").is_none_or(launch::installed)
}

/// An `Exec` line as arguments: quotes come off, and field codes go, since
/// apex gives an app no files to open.
fn exec_argv(exec: &str, name: &str) -> Vec<String> {
    let mut argv = Vec::new();
    // The argument being read, once it has begun.
    let mut arg: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                arg.get_or_insert_default();
            }
            '\\' if quoted => arg.get_or_insert_default().extend(chars.next()),
            '%' => match chars.next() {
                Some('%') => arg.get_or_insert_default().push('%'),
                Some('c') => arg.get_or_insert_default().push_str(name),
                _ => {}
            },
            ' ' | '\t' if !quoted => argv.extend(arg.take()),
            c => arg.get_or_insert_default().push(c),
        }
    }
    argv.extend(arg);
    argv
}

/// Every app this desktop's menus would list.
fn shown() -> impl Iterator<Item = (String, Entry)> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    files().into_iter().filter_map(move |(id, path)| {
        let entry = parse(&std::fs::read_to_string(path).ok()?);
        is_shown(&entry, &desktop).then_some((id, entry))
    })
}

/// Every app, with its icon.
pub fn list() -> Vec<IndexedApp> {
    let themes = Themes::load();
    shown()
        .map(|(id, entry)| IndexedApp {
            name: entry["Name"].as_str().into(),
            app_id: id.into(),
            icon: entry.get("Icon").and_then(|i| themes.get(i)).map(Arc::new),
        })
        .collect()
}

/// What starts an app, or nothing when it is not a program.
fn command(entry: &Entry) -> Vec<String> {
    let argv = exec_argv(&entry["Exec"], &entry["Name"]);
    if entry.get("Terminal").is_some_and(|t| t == "true") {
        launch::in_terminal(argv)
    } else {
        argv
    }
}

/// What starts the app `name` is, or is part of, the name of: "chrome" for
/// Google Chrome.
pub fn command_of(name: &str) -> Option<Vec<String>> {
    let name = name.to_lowercase();
    shown()
        .filter(|(_, entry)| entry["Name"].to_lowercase().contains(&name))
        // The one the name is most of.
        .min_by_key(|(id, entry)| (entry["Name"].len(), id.clone()))
        .map(|(_, entry)| command(&entry))
}

fn find(id: &str) -> Option<PathBuf> {
    files().into_iter().find(|f| f.0 == id).map(|f| f.1)
}

/// Whether a file in a source folder is one to list: a program or a script.
pub fn is_launchable(path: &Path) -> bool {
    let hidden = path
        .file_name()
        .is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
    !hidden
        && path.is_file()
        && path
            .to_str()
            .is_some_and(|p| crate::script::is_script(p) || launch::installed(p))
}

/// Start an entry. Returns true on success.
pub fn launch(app_id: &str) -> bool {
    if app_id.starts_with('/') {
        return launch::start(&[app_id.to_string()], launch::folder(app_id));
    }
    let text = find(app_id).and_then(|path| std::fs::read_to_string(path).ok());
    let entry = parse(&text.unwrap_or_default());
    if !entry.contains_key("Exec") || !entry.contains_key("Name") {
        crate::dlog!("apps: {app_id} is gone");
        return false;
    }
    let dir = entry.get("Path").map_or("", String::as_str);
    launch::start(&command(&entry), dir)
}

/// Linux apps ask for the administrator's rights themselves when they need
/// them, and few run at all when started with them.
pub fn can_elevate(_app_id: &str) -> bool {
    false
}

pub fn launch_as_admin(_app_id: &str) -> bool {
    false
}

/// The file an entry came from.
pub fn file(app_id: &str) -> Option<String> {
    if app_id.starts_with('/') {
        return Some(app_id.to_string());
    }
    find(app_id)?.to_str().map(str::to_string)
}

/// Show where an entry came from.
pub fn reveal(app_id: &str) -> bool {
    file(app_id).is_some_and(|file| launch::reveal(&file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_main_group_is_read_and_its_escapes_come_off() {
        let e = parse(
            "# a comment\n[Desktop Entry]\nName = Files \nName[de]=Dateien\n#Exec=no\n\
             Exec=sh -c \"a \\\\\\\\b\"\nComment=one\\ntwo\\sthree\\q\n\n\
             [Desktop Action new]\nName=New Window\nExec=other\n",
        );
        assert_eq!(e["Name"], "Files");
        assert_eq!(e["Exec"], r#"sh -c "a \\b""#);
        assert_eq!(e["Comment"], "one\ntwo three\\q");
        assert!(parse("Name=no group\n").is_empty());
    }

    #[test]
    fn exec_lines_split_like_the_specification_says() {
        let argv = |exec| exec_argv(exec, "My App");
        assert_eq!(argv("firefox %u"), ["firefox"]);
        assert_eq!(
            argv("app --name=%c --at 100%% %F"),
            ["app", "--name=My App", "--at", "100%"]
        );
        assert_eq!(
            argv(r#""/opt/My App/run" --flag "" x"#),
            ["/opt/My App/run", "--flag", "", "x"]
        );
        assert_eq!(
            argv(r#"sh -c "echo \"\$HOME\" \\ \`""#),
            ["sh", "-c", r#"echo "$HOME" \ `"#]
        );
        assert!(argv("").is_empty());
    }

    #[test]
    fn entries_that_menus_hide_are_not_listed() {
        let shown = |extra: &str, desktop: &str| {
            is_shown(
                &parse(&format!("[Desktop Entry]\nName=X\nExec=x\n{extra}")),
                desktop,
            )
        };
        assert!(shown("Type=Application\n", ""));
        assert!(!shown("Type=Link\n", ""));
        assert!(!shown("NoDisplay=true\n", ""));
        assert!(!shown("Hidden=true\n", ""));
        assert!(shown("NoDisplay=false\n", ""));
        assert!(shown("OnlyShowIn=GNOME;Hyprland;\n", "Hyprland"));
        assert!(!shown("OnlyShowIn=GNOME;\n", "Hyprland"));
        assert!(!shown("OnlyShowIn=GNOME;\n", ""));
        assert!(!shown("NotShowIn=ubuntu;GNOME\n", "ubuntu:GNOME"));
        assert!(shown("NotShowIn=KDE;\n", "ubuntu:GNOME"));
        assert!(shown("TryExec=sh\n", ""));
        assert!(!shown("TryExec=no-such-program-here\n", ""));
        assert!(!shown("Exec=\n", ""));
    }
}
