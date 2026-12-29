//! Search plugin: fuzzy application search.
//!
//! On Windows the list is the shell's AppsFolder, the same one the Start
//! menu shows: classic desktop apps (Start Menu shortcuts) and packaged/UWP
//! apps (Notepad, Settings, Store apps). On Linux it is the `.desktop`
//! entries. It comes from [`crate::appindex`]: a helper process builds it and
//! writes it to disk, and this plugin only ever reads the file, so the
//! enumeration and imaging libraries never load into the launcher. Loading
//! and refreshing happen on a background thread; results are swapped in on
//! the first query that finds them ready.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::appindex::{self, AppIndex};
use crate::apps;
use crate::fuzzy::{Query, Target};
use crate::plugin::{Action, ActionResult, Aliases, Icon, Plugin, ResultItem};
use crate::script::{self, Window};

use super::placed;

pub const ID: &str = "search";

struct AppEntry {
    /// Display name.
    name: Arc<str>,
    matched: Target,
    /// What [`crate::apps`] launches it by.
    app_id: Arc<str>,
    icon: Option<Arc<Icon>>,
}

impl AppEntry {
    fn from_index(app: appindex::IndexedApp) -> Self {
        Self {
            matched: Target::new(&app.name),
            name: app.name,
            app_id: app.app_id,
            icon: app.icon,
        }
    }

    fn item(&self, alias: Option<Arc<str>>, score: i32) -> ResultItem {
        ResultItem {
            plugin: ID,
            title: self.name.clone(),
            badge: alias,
            category: "".into(),
            subtitle: "Application".into(),
            payload: self.app_id.clone(),
            score,
            icon: self.icon.clone(),
        }
    }
}

pub struct Search {
    entries: Vec<AppEntry>,
    pending: Option<Receiver<Vec<AppEntry>>>,
    /// The `[aliases]` table, shared with the quicklinks plugin. Updated by
    /// the Set/Remove Alias actions, which also write the config file.
    aliases: Aliases,
}

fn entries_of(index: AppIndex) -> Vec<AppEntry> {
    index.apps.into_iter().map(AppEntry::from_index).collect()
}

/// Load the index on a background thread so startup - and reloads - never
/// block the UI.
///
/// At startup the last index on disk is delivered first, so the first
/// summon already has every app, and the helper then rebuilds it to catch
/// installs and removals; that second delivery supersedes the first. A
/// reload skips the stale copy and only delivers the rebuilt one. If the
/// helper cannot run at all, the index is built in-process instead - that
/// costs the memory the helper exists to save, but apex keeps working.
fn spawn_index(use_cached: bool) -> Receiver<Vec<AppEntry>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let mut delivered = false;
        if use_cached && let Some(index) = appindex::load() {
            delivered = tx.send(entries_of(index)).is_ok();
            crate::window::list_changed();
        }
        let fresh = if appindex::run_helper() {
            appindex::load()
        } else {
            crate::dlog!("search: index helper failed, indexing in-process");
            let sources = crate::config::Config::load().list_values(crate::config::SOURCES);
            Some(appindex::build(&sources))
        };
        if let Some(index) = fresh {
            crate::dlog!(
                "search: indexed {} apps in {:.1?}",
                index.apps.len(),
                started.elapsed()
            );
            // Ignored if the receiver is gone: a later reload supersedes this.
            let _ = tx.send(entries_of(index));
            crate::window::list_changed();
        } else if !delivered {
            crate::dlog!("search: no index available");
        }
    });
    rx
}

impl Search {
    pub fn new(aliases: Aliases) -> Self {
        Self {
            entries: Vec::new(),
            pending: Some(spawn_index(true)),
            aliases,
        }
    }

    /// One that lists `index` and nothing else.
    #[cfg(test)]
    pub fn with_index(index: AppIndex, aliases: Aliases) -> Self {
        Self {
            entries: entries_of(index),
            pending: None,
            aliases,
        }
    }

    /// Swap in the newest index the background thread has delivered.
    ///
    /// Drains rather than taking one message: the startup thread delivers
    /// the cached index and then the rebuilt one, and only the last matters.
    fn poll_index(&mut self) {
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
}

impl Plugin for Search {
    fn id(&self) -> &'static str {
        ID
    }

    fn refresh(&mut self) {
        // Aliases come back from disk too, so editing the config by hand and
        // reloading is enough - no restart. Source folders are read by the
        // helper itself.
        self.aliases
            .reload(crate::config::Config::load().aliases_map());
        // The current index stays in place until the rebuild lands, so the
        // list never blinks empty.
        self.pending = Some(spawn_index(false));
    }

    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        self.poll_index();
        let ranker = self.aliases.ranker(q);
        for e in &self.entries {
            if let Some((score, alias)) = ranker.rank(&e.matched, &e.app_id) {
                out.push(e.item(alias, score));
            }
        }
    }

    fn item_for(&mut self, payload: &str) -> Option<ResultItem> {
        self.poll_index();
        let e = self.entries.iter().find(|e| *e.app_id == *payload)?;
        // Score is irrelevant here: the shell orders these by frecency.
        Some(e.item(self.aliases.of(&e.app_id), 0))
    }

    fn browse(&mut self, limit: usize, out: &mut Vec<ResultItem>) {
        self.poll_index();
        // `entries` is sorted by name at index time, so this pads the list
        // alphabetically - stable and predictable, and it disappears as
        // launch history fills the rows above it.
        let placed = placed(out, ID);
        out.extend(
            self.entries
                .iter()
                .filter(|e| !placed.contains(&e.app_id))
                .take(limit)
                .map(|e| e.item(self.aliases.of(&e.app_id), 0)),
        );
    }

    fn activate(&mut self, item: &ResultItem, _args: &[String]) -> ActionResult {
        if launch(&item.payload) {
            ActionResult::Close
        } else {
            // Leave the window up so the failure is visible rather than
            // looking like a successful launch.
            ActionResult::Done
        }
    }

    fn actions(&self, item: &ResultItem) -> Vec<Action> {
        let script = is_script_file(&item.payload);
        let mut actions = vec![Action {
            id: "open",
            label: if script { "Run" } else { "Open" }.to_string(),
        }];
        // A script runs unseen; this runs it once where it can be watched.
        if script {
            actions.push(Action {
                id: "run_terminal",
                label: "Run in Terminal".to_string(),
            });
        }
        if script || apps::can_elevate(&item.payload) {
            actions.push(Action {
                id: "run_as_admin",
                label: "Run as Administrator".to_string(),
            });
        }
        actions.push(Action {
            id: "reveal",
            label: crate::launch::REVEAL_LABEL.to_string(),
        });
        if let Some(alias) = self.aliases.of(&item.payload) {
            actions.push(Action {
                id: "remove_alias",
                label: format!("Remove Alias \u{201c}{alias}\u{201d}"),
            });
        }
        actions.push(Action {
            id: "set_alias",
            label: "Set Alias\u{2026}".to_string(),
        });
        actions
    }

    fn run_action(&mut self, action_id: &str, item: &ResultItem, _args: &[String]) -> ActionResult {
        match action_id {
            "open" => {
                launch(&item.payload);
                ActionResult::Close
            }
            "run_terminal" => {
                script::run(&item.payload, &[], Window::Keep, false);
                ActionResult::Close
            }
            "run_as_admin" => {
                let started = if is_script_file(&item.payload) {
                    script::run(&item.payload, &[], Window::default(), true)
                } else {
                    apps::launch_as_admin(&item.payload)
                };
                if started {
                    ActionResult::Close
                } else {
                    // A declined UAC prompt (unelevated builds) lands here.
                    // Staying open is right: nothing was launched.
                    ActionResult::Done
                }
            }
            "reveal" => {
                apps::reveal(&item.payload);
                // Dismiss, not Close: looking at where an app lives is not
                // launching it, and shouldn't inflate its ranking.
                ActionResult::Dismiss
            }
            "set_alias" => ActionResult::RequestText {
                prompt: format!("Alias for {}", item.title),
                action_id: "set_alias",
            },
            "remove_alias" => {
                self.aliases.remove(&item.payload);
                crate::config::remove_alias_file(&item.payload);
                ActionResult::Done
            }
            _ => ActionResult::Done,
        }
    }

    fn submit_text(&mut self, action_id: &str, item: &ResultItem, text: &str) -> ActionResult {
        if action_id == "set_alias" {
            let alias = crate::config::sanitize_key(text);
            if !alias.is_empty() {
                self.aliases.set(&alias, &item.payload);
                crate::config::upsert_alias_file(&alias, &item.payload);
            }
        }
        ActionResult::Done
    }
}

/// Whether an entry is a script in a source folder, which runs with its
/// interpreter rather than whatever opens its file type.
fn is_script_file(app_id: &str) -> bool {
    script::is_script(app_id) && std::path::Path::new(app_id).is_file()
}

/// Launch an entry: a script by its interpreter, with no window, anything
/// else as the system starts it. Returns true on success.
fn launch(app_id: &str) -> bool {
    if is_script_file(app_id) {
        return script::run(app_id, &[], Window::default(), false);
    }
    apps::launch(app_id)
}
