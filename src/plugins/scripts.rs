//! Scripts: every script in a set of folders, each a command of its own -
//! drop a script into one and it runs by name, the way Raycast's script
//! directories work.
//!
//! The folders are the `[scripts]` list, numbered like `[sources]`:
//!
//! ```toml
//! [scripts]
//! 1 = '~\dotfiles\windows\scripts\apex'
//! 2 = 'D:\tools\scripts'
//! ```
//!
//! With no `[scripts]` section the list is
//! [`config::DEFAULT_SCRIPT_FOLDERS`], so every machine sharing a dotfiles
//! repo finds its scripts without a line of config. A folder that does not
//! exist on this machine is skipped without complaint, so one list can serve
//! several machines. Folders are read one level deep - helpers can live in a
//! subfolder - and may start with `~` and use `%NAME%` variables.
//!
//! A script runs as one in a source folder does (see [`crate::script`]):
//! with its interpreter, from its own folder, as the signed-in user, with no
//! window. The folders are read on a background thread, at startup and on
//! reload, so one on a slow or absent drive never holds up the launcher.
//!
//! One with the line `apex: list` in a comment near its top is an extension:
//! it opens a view of what it prints, a row to a line, with up to three
//! fields that tabs set apart: `title`, `subtitle`, `value`. Enter opens a
//! value with `://` in it as a link, and runs the script again with any other
//! as its argument. A row without one has its title for a value.

use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::config::{self, same_path};
use crate::fuzzy::{Query, Target};
use crate::icon;
use crate::plugin::Stock;
use crate::plugin::{Action, ActionResult, Aliases, Icon, NO_RESULTS, Note, Plugin, ResultItem};
use crate::script::{self, Window};

use super::placed;

pub const ID: &str = "scripts";

/// What makes a script an extension, and how many lines are read for it.
const MARK: &str = "apex: list";
const HEAD_LINES: usize = 10;

/// The most that is read of what an extension prints, in bytes.
const MAX_PRINTED: u64 = 1 << 20;

struct Entry {
    /// The script's full path, and the payload: launch history, aliases and
    /// hiding all key on it.
    path: Arc<str>,
    /// Its file name, without the extension.
    name: Arc<str>,
    matched: Target,
    /// Whether it is an extension.
    lists: bool,
}

impl Entry {
    fn new(path: String, name: String, lists: bool) -> Self {
        Self {
            matched: Target::new(&name),
            path: path.into(),
            name: name.into(),
            lists,
        }
    }
}

/// A line that an extension printed.
struct Row {
    title: Arc<str>,
    subtitle: String,
    value: Arc<str>,
    matched: Target,
}

impl Row {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t').map(str::trim);
        let title = fields.next().filter(|t| !t.is_empty())?;
        let subtitle = fields.next().unwrap_or_default();
        let value = fields.next().filter(|v| !v.is_empty()).unwrap_or(title);
        Some(Self {
            title: title.into(),
            subtitle: subtitle.to_string(),
            value: value.into(),
            matched: Target::new(&format!("{title} {subtitle}")),
        })
    }
}

/// The view of an extension that is open.
struct View {
    script: Arc<str>,
    rows: Vec<Row>,
    /// While it has yet to print them all.
    running: Option<(Receiver<Vec<Row>>, script::Reading)>,
}

impl View {
    fn open(script: &str) -> Self {
        let running = script::read(script).map(|(printed, reading)| {
            let (tx, rx) = std::sync::mpsc::channel();
            crate::platform::aside(move || {
                let mut bytes = Vec::new();
                let _ = printed.take(MAX_PRINTED).read_to_end(&mut bytes);
                let text = String::from_utf8_lossy(&bytes);
                // Ignored if the view was closed meanwhile.
                let _ = tx.send(text.lines().filter_map(Row::parse).collect());
                crate::window::list_changed();
            });
            (rx, reading)
        });
        Self {
            script: script.into(),
            rows: Vec::new(),
            running,
        }
    }

    /// Take in the rows once they are there.
    fn poll(&mut self) {
        if let Some((rows, _)) = &self.running
            && let Ok(rows) = rows.try_recv()
        {
            self.rows = rows;
            self.running = None;
        }
    }
}

fn is_link(value: &str) -> bool {
    value.contains("://")
}

pub struct Scripts {
    entries: Vec<Entry>,
    /// A read of the folders still in progress on a background thread.
    pending: Option<Receiver<Vec<Entry>>>,
    view: Option<View>,
    icon: Option<Arc<Icon>>,
    list_icon: Arc<Icon>,
    /// The `[aliases]` table, shared with the other plugins. A script's
    /// alias points at its path.
    aliases: Aliases,
}

impl Scripts {
    pub fn new(folders: Vec<String>, aliases: Aliases) -> Self {
        Self {
            entries: Vec::new(),
            pending: Some(spawn_scan(folders)),
            view: None,
            icon: icon::stock(Stock::Script).map(Arc::new),
            list_icon: Arc::new(Icon::glyph(Stock::List)),
            aliases,
        }
    }

    /// Swap in the newest read of the folders, once it has landed.
    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        loop {
            match rx.try_recv() {
                Ok(entries) => self.entries = entries,
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    return;
                }
                Err(TryRecvError::Empty) => return,
            }
        }
    }

    fn find(&self, path: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| same_path(&e.path, path))
    }

    fn item(&self, e: &Entry, alias: Option<Arc<str>>, score: i32) -> ResultItem {
        ResultItem {
            plugin: ID,
            title: e.name.clone(),
            badge: alias,
            category: "".into(),
            subtitle: if e.lists { "Extension" } else { "Script" }.into(),
            payload: e.path.clone(),
            score,
            icon: if e.lists {
                Some(self.list_icon.clone())
            } else {
                self.icon.clone()
            },
        }
    }
}

impl Plugin for Scripts {
    fn id(&self) -> &'static str {
        ID
    }

    fn refresh(&mut self) {
        let cfg = config::Config::load();
        // The current list stays until the new read lands, so it never
        // blinks empty.
        self.pending = Some(spawn_scan(cfg.script_folders()));
    }

    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        self.poll();
        let ranker = self.aliases.ranker(q);
        for e in &self.entries {
            if let Some((score, alias)) = ranker.rank(&e.matched, &e.path) {
                out.push(self.item(e, alias, score));
            }
        }
    }

    fn item_for(&mut self, payload: &str) -> Option<ResultItem> {
        self.poll();
        let e = self.find(payload)?;
        Some(self.item(e, self.aliases.of(&e.path), 0))
    }

    fn browse(&mut self, limit: usize, out: &mut Vec<ResultItem>) {
        self.poll();
        let placed = placed(out, ID);
        out.extend(
            self.entries
                .iter()
                .filter(|e| !placed.contains(&e.path))
                .take(limit)
                .map(|e| self.item(e, self.aliases.of(&e.path), 0)),
        );
    }

    fn takes_alias(&self, _payload: &str) -> bool {
        true
    }

    fn has_view(&self, payload: &str) -> bool {
        self.find(payload).is_some_and(|e| e.lists)
    }

    fn view(&mut self, payload: &str, q: &Query, out: &mut Vec<ResultItem>) -> Note {
        let view = self.view.get_or_insert_with(|| View::open(payload));
        view.poll();
        for row in &view.rows {
            if let Some(score) = q.filter(&row.matched) {
                out.push(ResultItem {
                    plugin: ID,
                    title: row.title.clone(),
                    badge: None,
                    category: "".into(),
                    subtitle: row.subtitle.clone().into(),
                    payload: row.value.clone(),
                    score,
                    icon: Some(self.list_icon.clone()),
                });
            }
        }
        if view.running.is_some() {
            "Loading\u{2026}".into()
        } else {
            NO_RESULTS
        }
    }

    fn view_closed(&mut self) {
        self.view = None;
    }

    fn verb(&self, item: &ResultItem) -> &'static str {
        let opens = match self.view {
            Some(_) => is_link(&item.payload),
            None => self.has_view(&item.payload),
        };
        if opens { "Open" } else { "Run" }
    }

    fn activate(&mut self, item: &ResultItem, _args: &[String]) -> ActionResult {
        if let Some(view) = &self.view {
            let value = &*item.payload;
            let started = if is_link(value) {
                crate::launch::open(value, None)
            } else {
                script::run(&view.script, &[value.to_string()], Window::Hidden, false)
            };
            // Not recorded: the row may be another one next time.
            return if started {
                ActionResult::Dismiss
            } else {
                ActionResult::Done
            };
        }
        if script::run(&item.payload, &[], Window::default(), false) {
            ActionResult::Close
        } else {
            // Leave the window up: nothing ran.
            ActionResult::Done
        }
    }

    fn actions(&self, item: &ResultItem) -> Vec<Action> {
        let action = |id, label: &str| Action {
            id,
            label: label.to_string(),
        };
        if self.view.is_some() {
            return vec![action("run", self.verb(item)), action("copy", "Copy")];
        }
        // A script runs unseen; this runs it once where it can be watched.
        let watch = action("run_terminal", "Run in Terminal");
        let reveal = action("reveal", crate::launch::REVEAL_LABEL);
        let copy = action("copy", "Copy Path");
        if self.has_view(&item.payload) {
            return vec![watch, reveal, copy];
        }
        let admin = action("run_as_admin", "Run as Administrator");
        vec![action("run", "Run"), watch, admin, reveal, copy]
    }

    fn run_action(&mut self, action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        let path = &*item.payload;
        let ran = |started: bool| {
            if started {
                ActionResult::Close
            } else {
                ActionResult::Done
            }
        };
        match action_id {
            "run" => self.activate(item, args),
            "copy" => ActionResult::Copy(path.to_string()),
            "run_terminal" => ran(script::run(path, &[], Window::Keep, false)),
            "run_as_admin" => ran(script::run(path, &[], Window::default(), true)),
            "reveal" => {
                crate::launch::reveal(path);
                // Dismiss, not Close: looking at a script is not running it,
                // and shouldn't inflate its ranking.
                ActionResult::Dismiss
            }
            _ => ActionResult::Done,
        }
    }
}

/// Read the folders on a background thread, so one on a slow or absent
/// drive never holds up the launcher.
fn spawn_scan(folders: Vec<String>) -> Receiver<Vec<Entry>> {
    let (tx, rx) = std::sync::mpsc::channel();
    crate::platform::aside(move || {
        // Ignored if the receiver is gone: a later reload supersedes this.
        let _ = tx.send(scan(&folders));
        crate::window::list_changed();
    });
    rx
}

/// Every script directly inside `folders`, sorted by name. A folder that
/// does not exist on this machine, or cannot be read, is skipped without
/// complaint.
fn scan(folders: &[String]) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for folder in folders {
        let dir = config::expand_path(folder);
        let Ok(listing) = std::fs::read_dir(&dir) else {
            crate::dlog!("scripts: no folder {dir:?} here, skipping it");
            continue;
        };
        for item in listing.flatten() {
            let path = item.path();
            let (Some(full), Some(name)) =
                (path.to_str(), path.file_stem().and_then(|s| s.to_str()))
            else {
                continue;
            };
            // A folder named like a script is not one.
            if !script::is_script(full) || !path.is_file() {
                continue;
            }
            // The same folder listed twice, written two ways.
            if entries.iter().any(|e| same_path(&e.path, full)) {
                continue;
            }
            let lists = is_extension(&path);
            entries.push(Entry::new(full.to_string(), name.to_string(), lists));
        }
    }
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

/// Whether the script at `path` has the [`MARK`] near its top, in a comment
/// of whichever kind its language has.
fn is_extension(path: &std::path::Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    // Lines that never end would be read whole.
    let head = BufReader::with_capacity(1024, file.take(4096)).split(b'\n');
    head.map_while(Result::ok).take(HEAD_LINES).any(|line| {
        let line = String::from_utf8_lossy(&line).to_lowercase();
        let words = line.trim_start_matches(|c: char| !c.is_alphanumeric());
        words.strip_prefix("rem ").unwrap_or(words).trim() == MARK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::ALIAS_BOOST;

    /// A folder of files under `target`, removed again afterwards. A name
    /// ending in `\` is made a folder.
    struct Fixture(std::path::PathBuf);

    impl Fixture {
        fn new(name: &str, files: &[&str]) -> Self {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!("scripts-test-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for file in files {
                let path = dir.join(file);
                if file.ends_with('/') {
                    std::fs::create_dir_all(&path).unwrap();
                } else {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, "").unwrap();
                }
            }
            Self(dir)
        }

        fn dir(&self) -> String {
            self.0.to_str().unwrap().to_string()
        }

        fn file(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_string()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| &*e.name).collect()
    }

    fn plugin(entries: Vec<Entry>) -> Scripts {
        Scripts {
            entries,
            pending: None,
            view: None,
            icon: None,
            list_icon: Arc::new(Icon::glyph(Stock::List)),
            aliases: Aliases::default(),
        }
    }

    #[test]
    fn every_script_directly_in_a_folder_is_found() {
        let f = Fixture::new(
            "found",
            &[
                "flush-dns.ps1",
                "Backup.sh",
                "build.py",
                "tool.pyw",
                "notes.txt",
                "app.exe",
                "helpers/lib.ps1",
                "not-a-script.ps1/",
            ],
        );
        let entries = scan(&[f.dir()]);
        // Sorted by name whatever its case; one level deep; files only.
        assert_eq!(names(&entries), ["Backup", "build", "flush-dns", "tool"]);
        assert_eq!(&*entries[2].path, f.file("flush-dns.ps1"));
    }

    #[test]
    fn a_folder_that_is_not_here_is_skipped_and_one_listed_twice_counts_once() {
        let f = Fixture::new("skipped", &["a.ps1", "b.py"]);
        let entries = scan(&[
            r"Q:\no\such\folder".to_string(),
            r"~\apex-surely-no-such-folder".to_string(),
            String::new(),
            f.dir(),
            // The same folder, written with forward slashes and a trailing
            // one.
            format!("{}/", f.dir().replace('\\', "/")),
        ]);
        assert_eq!(names(&entries), ["a", "b"]);
        assert_eq!(&*entries[0].path, f.file("a.ps1"));
        // Nothing at all to read is no error either.
        assert!(scan(&[]).is_empty());
    }

    #[test]
    fn a_new_plugin_reads_its_folders_in_the_background() {
        let f = Fixture::new("background", &["flush-dns.ps1"]);
        let mut p = Scripts::new(vec![f.dir()], Aliases::default());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let item = loop {
            if let Some(item) = p.item_for(&f.file("flush-dns.ps1")) {
                break item;
            }
            assert!(std::time::Instant::now() < deadline, "never read");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(&*item.title, "flush-dns");
        assert_eq!(item.subtitle, "Script");
        assert_eq!(item.plugin, ID);
    }

    #[test]
    fn scripts_are_found_by_name_and_alias() {
        let mut p = plugin(vec![
            Entry::new(r"C:\s\flush-dns.ps1".into(), "flush-dns".into(), false),
            Entry::new(r"C:\s\deploy.sh".into(), "deploy".into(), false),
        ]);
        let mut out = Vec::new();
        p.query(&Query::new("dns"), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(&*out[0].payload, r"C:\s\flush-dns.ps1");

        // An exact alias hit ranks first, and shows as the badge.
        p.aliases.set("fd", r"C:\s\flush-dns.ps1");
        out.clear();
        p.query(&Query::new("fd"), &mut out);
        assert_eq!(&*out[0].payload, r"C:\s\flush-dns.ps1");
        assert!(out[0].score >= ALIAS_BOOST);
        assert_eq!(out[0].badge.as_deref(), Some("fd"));

        // Paths compare as the system compares them.
        let other_case = p.item_for(r"c:\S\FLUSH-DNS.PS1");
        assert_eq!(other_case.is_some(), same_path("a", "A"));
        assert!(p.item_for(r"C:\s\gone.ps1").is_none());
    }

    #[test]
    fn browse_skips_what_history_already_placed() {
        let mut p = plugin(vec![
            Entry::new(r"C:\s\a.ps1".into(), "a".into(), false),
            Entry::new(r"C:\s\b.ps1".into(), "b".into(), false),
        ]);
        let mut out = vec![p.item_for(r"C:\s\a.ps1").unwrap()];
        p.browse(8, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(&*out[1].payload, r"C:\s\b.ps1");
    }

    #[test]
    fn a_script_offers_running_it_watching_it_and_finding_it() {
        let p = plugin(vec![Entry::new(r"C:\s\a.ps1".into(), "a".into(), false)]);
        let item = p.item(&p.entries[0], None, 0);
        let ids: Vec<&str> = p.actions(&item).iter().map(|a| a.id).collect();
        assert_eq!(
            ids,
            ["run", "run_terminal", "run_as_admin", "reveal", "copy"]
        );
    }

    #[test]
    fn an_extension_says_so_near_its_top() {
        let f = Fixture::new("mark", &["a.sh"]);
        let path = f.0.join("a.sh");
        for (text, is) in [
            ("#!/bin/sh\n# apex: list\necho a\n", true),
            ("REM Apex: List\r\n", true),
            (":: apex: list\r\n", true),
            ("<#\n  apex: list\n#>\n", true),
            ("# apex: listen\n", false),
            ("echo apex: list\n", false),
            ("", false),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(is_extension(&path), is, "{text:?}");
        }
        let late = "#\n".repeat(HEAD_LINES) + "# apex: list\n";
        std::fs::write(&path, late).unwrap();
        assert!(!is_extension(&path));
    }

    #[test]
    fn a_printed_line_is_a_title_a_subtitle_and_a_value() {
        let fields = |line: &str| {
            Row::parse(line).map(|r| (r.title.to_string(), r.subtitle, r.value.to_string()))
        };
        let row = |t: &str, s: &str, v: &str| Some((t.to_string(), s.to_string(), v.to_string()));
        assert_eq!(fields("One"), row("One", "", "One"));
        assert_eq!(fields("One\ttwo\r"), row("One", "two", "One"));
        assert_eq!(fields("One\t\thttps://x"), row("One", "", "https://x"));
        assert_eq!(fields("One\t two \t3\t4"), row("One", "two", "3"));
        assert_eq!(fields("\ttwo\t3"), None);
        assert_eq!(fields(""), None);
    }

    /// From the file to the rows, and back to the script with one of them.
    #[test]
    #[cfg(not(windows))]
    fn an_extension_lists_what_it_prints_and_gets_the_picked_row_back() {
        let f = Fixture::new("extension", &["fruit.sh"]);
        let picked = f.file("picked");
        std::fs::write(
            f.0.join("fruit.sh"),
            format!(
                "#!/bin/sh\n# apex: list\n\
                 if [ $# -gt 0 ]; then printf %s \"$1\" > '{picked}.new'; mv '{picked}.new' '{picked}'; exit; fi\n\
                 printf 'Apple\\tred\\ta 1\\nPear\\tgreen\\n'\n"
            ),
        )
        .unwrap();
        let mut p = plugin(scan(&[f.dir()]));
        let script = f.file("fruit.sh");
        assert!(p.has_view(&script));
        let wait = |ready: &mut dyn FnMut() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !ready() {
                assert!(std::time::Instant::now() < deadline, "it never came");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let mut rows = Vec::new();
        wait(&mut || {
            rows.clear();
            p.view(&script, &Query::new(""), &mut rows) == NO_RESULTS
        });
        assert_eq!(rows.len(), 2);
        assert_eq!((&*rows[0].title, &*rows[0].payload), ("Apple", "a 1"));
        rows.clear();
        p.view(&script, &Query::new("gre"), &mut rows);
        assert_eq!(rows.len(), 1);
        assert_eq!(&*rows[0].title, "Pear");

        let mut apple = Vec::new();
        p.view(&script, &Query::new("app"), &mut apple);
        assert_eq!(p.verb(&apple[0]), "Run");
        assert!(matches!(p.activate(&apple[0], &[]), ActionResult::Dismiss));
        wait(&mut || std::path::Path::new(&picked).exists());
        assert_eq!(std::fs::read_to_string(&picked).unwrap(), "a 1");
    }
}
