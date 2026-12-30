//! Plugin architecture.
//!
//! Every apex capability ships as a [`Plugin`]. The first one is `Search`
//! (application search); more arrive over time. Disabled plugins are never
//! constructed: zero memory, zero threads, zero startup cost. The core stays
//! a thin shell around whatever plugins the user enabled.

use std::borrow::Cow;
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::rc::Rc;
use std::sync::Arc;

use crate::fuzzy::{Query, Target};

/// Added to the score of a row whose alias is exactly what was typed; large
/// enough to always rank first.
pub const ALIAS_BOOST: i32 = 2000;

/// An icon: premultiplied BGRA, row-major, `width * 4` pitch.
/// Device-independent so it survives render-target recreation; shared via
/// `Arc` between the plugin's cache and result items.
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pixels: Pixels,
}

enum Pixels {
    Here(Vec<u8>),
    /// One of [`crate::glyphs`], drawn when it is needed.
    Glyph(Stock),
    /// In this file, from this byte on. Where the hundreds of the index stay:
    /// only the few on screen are ever read.
    Stored(Arc<File>, u64),
}

/// The very same one, not one that looks alike.
impl PartialEq for Icon {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Icon {
    pub fn new(width: u32, height: u32, bgra: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels: Pixels::Here(bgra),
        }
    }

    pub fn stored(width: u32, height: u32, file: Arc<File>, at: u64) -> Self {
        Self {
            width,
            height,
            pixels: Pixels::Stored(file, at),
        }
    }

    pub fn glyph(which: Stock) -> Self {
        Self {
            width: crate::glyphs::PX,
            height: crate::glyphs::PX,
            pixels: Pixels::Glyph(which),
        }
    }

    /// The pixels, read from disk each time for a stored icon: whatever draws
    /// it keeps them while it is on screen. Always as many as the size says,
    /// clear ones if the file no longer has them.
    pub fn bgra(&self) -> Cow<'_, [u8]> {
        match &self.pixels {
            Pixels::Here(bgra) => bgra.into(),
            Pixels::Glyph(which) => crate::glyphs::bgra(*which).into(),
            Pixels::Stored(file, at) => {
                let mut bgra = vec![0; (self.width * self.height * 4) as usize];
                let mut file: &File = file;
                let read = file
                    .seek(SeekFrom::Start(*at))
                    .and_then(|_| file.read_exact(&mut bgra));
                if let Err(e) = read {
                    crate::dlog!("icon: could not be read: {e}");
                    bgra.fill(0);
                }
                bgra.into()
            }
        }
    }
}

/// The generic icons, for rows with no picture of their own.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Stock {
    Application,
    Folder,
    Internet,
    Script,
    List,
    Calculator,
    Windows,
    Clipboard,
    Settings,
    Lock,
    Sleep,
    LogOut,
    Restart,
    Power,
    Trash,
}

/// A single search result row. One is made for every match on every keystroke,
/// so its texts are shared with the plugin that has them, not copied.
#[derive(PartialEq)]
pub struct ResultItem {
    /// Id of the plugin that produced this item.
    pub plugin: &'static str,
    pub title: Arc<str>,
    /// Short label drawn as a pill immediately after the title: the alias
    /// that reaches this item. Kept separate from `subtitle` so it can sit
    /// next to the name rather than in the right-hand type column. The shell
    /// reads it as the alias too: typing it, then Space, jumps into the
    /// item's [arguments](Plugin::arguments).
    pub badge: Option<Arc<str>>,
    /// Dimmed label drawn right after the title (before the alias pill), the
    /// group the item belongs to - e.g. "Apex" for a command. Empty when the
    /// item has no meaningful category. Distinct from `subtitle`, the
    /// right-hand type column.
    pub category: Cow<'static, str>,
    pub subtitle: Cow<'static, str>,
    /// Plugin-specific payload (e.g. path of the shortcut to launch).
    pub payload: Arc<str>,
    /// Relevance; higher sorts first.
    pub score: i32,
    pub icon: Option<Arc<Icon>>,
}

/// The `[aliases]` table (alias -> target: an app id or a quicklink key),
/// shared by every plugin that offers aliases. One table, not a copy per
/// plugin: an alias moved from an app to a quicklink is then gone from the
/// app at once, instead of both carrying it until the next reload.
///
/// Only memory lives here; the shell, which changes an alias, also writes the
/// config file (`config::upsert_alias_file` / `remove_alias_file`), which
/// keeps this usable in tests without touching disk.
#[derive(Clone, Default)]
pub struct Aliases(Rc<RefCell<HashMap<Arc<str>, String>>>);

impl Aliases {
    pub fn new(map: HashMap<String, String>) -> Self {
        let aliases = Self::default();
        aliases.reload(map);
        aliases
    }

    /// Replace the whole table, e.g. after re-reading the config file.
    pub fn reload(&self, map: HashMap<String, String>) {
        *self.0.borrow_mut() = map.into_iter().map(|(a, t)| (a.into(), t)).collect();
    }

    /// The alias pointing at `target`, if any. Targets compare
    /// case-insensitively: quicklink keys are lower-cased by the config
    /// parser while a hand-written alias value may not be, and on Windows
    /// app ids are paths and AppUserModelIDs, which are case-insensitive
    /// anyway.
    pub fn of(&self, target: &str) -> Option<Arc<str>> {
        alias_of(&self.0.borrow(), target)
    }

    /// Point `alias` at `target`, keeping the file's rule of one alias per
    /// target and one target per alias.
    pub fn set(&self, alias: &str, target: &str) {
        let mut map = self.0.borrow_mut();
        map.retain(|a, t| **a != *alias && !t.eq_ignore_ascii_case(target));
        map.insert(alias.into(), target.to_string());
    }

    /// Drop whatever alias points at `target`.
    pub fn remove(&self, target: &str) {
        self.0
            .borrow_mut()
            .retain(|_, t| !t.eq_ignore_ascii_case(target));
    }

    /// What ranks entries that can have an alias against `query`.
    pub fn ranker<'a>(&'a self, query: &'a Query<'a>) -> Ranker<'a> {
        let aliases = self.0.borrow();
        let meant = aliases
            .iter()
            .find(|(alias, _)| query.is(alias))
            .map(|(_, target)| target.clone());
        Ranker {
            query,
            aliases,
            meant,
        }
    }
}

fn alias_of(aliases: &HashMap<Arc<str>, String>, target: &str) -> Option<Arc<str>> {
    aliases
        .iter()
        .find(|(_, t)| t.eq_ignore_ascii_case(target))
        .map(|(a, _)| a.clone())
}

/// Ranks entries against one query, by name and by alias.
pub struct Ranker<'a> {
    query: &'a Query<'a>,
    aliases: Ref<'a, HashMap<Arc<str>, String>>,
    /// The target of the alias that was typed, if one was.
    meant: Option<String>,
}

impl Ranker<'_> {
    /// The score of an entry and the alias to show beside it, or `None` when
    /// it does not match.
    pub fn rank(&self, name: &Target, target: &str) -> Option<(i32, Option<Arc<str>>)> {
        let meant = self
            .meant
            .as_ref()
            .is_some_and(|t| t.eq_ignore_ascii_case(target));
        let score = match name.score(self.query) {
            Some(score) => score + if meant { ALIAS_BOOST } else { 0 },
            None if meant => ALIAS_BOOST,
            None => return None,
        };
        Some((score, alias_of(&self.aliases, target)))
    }
}

/// An entry in the actions panel (Ctrl+K) for a selected result.
#[derive(Clone)]
pub struct Action {
    pub id: &'static str,
    pub label: String,
}

/// An input a result takes before it runs, such as a quicklink's
/// `{argument}`. Each is a field typed into after the query, in the search
/// bar itself; the values reach [`Plugin::activate`] in the same order.
#[derive(Clone, PartialEq, Debug)]
pub struct Argument {
    /// Shown in the field while it is empty.
    pub name: String,
    /// Whether the result refuses to run while this is empty. An argument
    /// with a default value is optional.
    pub required: bool,
}

/// One editable line in a [`ActionResult::RequestForm`] form.
pub struct FormField {
    pub label: String,
    pub value: String,
}

impl FormField {
    pub fn new(label: &str, value: &str) -> Self {
        Self {
            label: label.to_string(),
            value: value.to_string(),
        }
    }
}

/// Operations a plugin can ask for but cannot carry out itself, because they
/// need the window handle or the process.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ShellCommand {
    Quit,
    Restart,
    ToggleTray,
    ClearHistory,
    /// List hidden entries so they can be restored.
    ShowHidden,
    /// List configured source folders so they can be removed.
    ShowSources,
    /// List every source and its items, so entries can be turned on or off.
    ShowManage,
    /// List apex's settings, each to be changed right there.
    ShowSettings,
    /// The config was read anew: take up what of it is the window's.
    Settings,
}

/// What the UI should do after a plugin handled an action.
pub enum ActionResult {
    /// Back to search mode; results are re-queried.
    Done,
    /// The item was launched: hide the window and record it in launch
    /// history, so it ranks higher next time.
    Close,
    /// Hide the window without recording anything. For side-actions such as
    /// revealing a file, which shouldn't inflate the item's ranking.
    Dismiss,
    /// Reload every plugin from disk and return to the default list. Not
    /// recorded: reloading is not launching anything.
    Refresh,
    /// Put this on the clipboard and hide the window. Not recorded.
    Copy(String),
    /// Ask which of these to do, in the actions panel. For what cannot be
    /// undone, with the harmless one first.
    Choose(Vec<Action>),
    /// Hand a shell-level operation up to the window. Not recorded.
    Shell(ShellCommand),
    /// Open a one-line text input (e.g. "set alias"); the entered text is
    /// delivered to [`Plugin::submit_text`] with `action_id`.
    RequestText {
        prompt: String,
        action_id: &'static str,
    },
    /// Open a multi-field form (e.g. create/edit a quicklink). The edited
    /// fields are delivered to [`Plugin::submit_form`] with `action_id`.
    RequestForm {
        title: String,
        action_id: &'static str,
        fields: Vec<FormField>,
    },
    /// Not run: a required [argument](Plugin::arguments) is empty. Back to
    /// search with the caret in the first empty one; once it is filled in,
    /// Enter runs the item again.
    RequestArguments,
}

/// What is shown in place of a list with nothing in it.
pub type Note = Cow<'static, str>;

pub const NO_RESULTS: Note = Cow::Borrowed("No Results");

pub trait Plugin {
    /// Stable identifier, also used in the config file.
    fn id(&self) -> &'static str;

    /// Append matches for `q` to `out`. Called on every keystroke - must be fast.
    /// Never called with an empty query; see [`Plugin::item_for`].
    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>);

    /// Rebuild a result for a payload this plugin produced earlier.
    ///
    /// The shell keeps frecency keyed by `(plugin, payload)` and uses this to
    /// materialise the most-used entries while the query is empty, so only
    /// the handful actually shown are ever built. Return `None` if the
    /// payload no longer exists - an uninstalled app, a deleted quicklink -
    /// and the row is simply skipped. Plugins that opt out never appear on an
    /// empty query.
    fn item_for(&mut self, _payload: &str) -> Option<ResultItem> {
        None
    }

    /// Append up to `limit` of this plugin's own entries, in whatever order
    /// it considers natural.
    ///
    /// Used to pad the empty-query list once launch history runs out, so a
    /// fresh install still looks like a launcher rather than a blank box.
    /// Implementations must skip payloads already present in `out` to avoid
    /// repeating a row that history already placed above.
    fn browse(&mut self, _limit: usize, _out: &mut Vec<ResultItem>) {}

    /// Append every item this plugin can produce, for the sources view
    /// where each is shown with an on/off switch. Unlike [`Plugin::browse`]
    /// this is not a padding list: plugins that stay out of the default
    /// list (apex's own commands) still belong here. The default is the
    /// full browse.
    fn catalogue(&mut self, out: &mut Vec<ResultItem>) {
        self.browse(usize::MAX, out);
    }

    /// Reload whatever this plugin caches from disk.
    ///
    /// Triggered by [`ActionResult::Refresh`] and applied to every plugin, so
    /// one command picks up newly installed apps *and* hand-edits to the
    /// config file. Anything slow belongs on a background thread: this runs
    /// on the UI thread.
    fn refresh(&mut self) {}

    /// Whether the alias of one of this plugin's rows is for the shell to set
    /// and remove, from the actions panel. Its payload is what the alias
    /// points at, so that must not change.
    fn takes_alias(&self, _payload: &str) -> bool {
        false
    }

    /// Whether an item opens a view: a list of this plugin's own, in place of
    /// everything, that typing filters. While one is open no other plugin is
    /// asked for anything, so a long list costs nothing outside of it.
    fn has_view(&self, _payload: &str) -> bool {
        false
    }

    /// Append the rows of the view that the item `payload` opens: those that
    /// match `q`, which may be empty (see [`Query::filter`]). They are shown
    /// best first, and otherwise in the order given. Returns what to say when
    /// there are none.
    fn view(&mut self, _payload: &str, _q: &Query, _out: &mut Vec<ResultItem>) -> Note {
        NO_RESULTS
    }

    /// The view that was open is no more, so what it showed can go.
    fn view_closed(&mut self) {}

    /// The window is about to come up. It waits for this, so anything slow
    /// belongs on a background thread.
    fn summoned(&mut self) {}

    /// Text was put on the clipboard, by any program. Only called while the
    /// clipboard plugin is on.
    fn copied(&mut self, _text: &str) {}

    /// Inputs `item` takes before it runs, typed into fields after the
    /// query. Asked for the selected row only, each time the selection or
    /// the results change, so it must be cheap. Empty for most items.
    fn arguments(&self, _item: &ResultItem) -> Vec<Argument> {
        Vec::new()
    }

    /// What Enter does to `item`, in a word, for the bottom bar.
    fn verb(&self, _item: &ResultItem) -> &'static str {
        "Open"
    }

    /// Run the default action for `item` - the Enter key.
    ///
    /// `args` holds what was typed for each of [`Plugin::arguments`], in
    /// order and trimmed; it is empty for an item that takes none. Returns
    /// the same [`ActionResult`] as a panel action, so Enter can open a
    /// prompt or a form rather than only launching something.
    fn activate(&mut self, item: &ResultItem, args: &[String]) -> ActionResult;

    /// Entries for the actions panel. Empty = no panel for this item.
    fn actions(&self, _item: &ResultItem) -> Vec<Action> {
        Vec::new()
    }

    /// Run a panel action. `args` is as for [`Plugin::activate`], for the
    /// actions that run the item.
    fn run_action(
        &mut self,
        _action_id: &str,
        _item: &ResultItem,
        _args: &[String],
    ) -> ActionResult {
        ActionResult::Done
    }

    /// Commit text entered after [`ActionResult::RequestText`].
    fn submit_text(&mut self, _action_id: &str, _item: &ResultItem, _text: &str) -> ActionResult {
        ActionResult::Done
    }

    /// Commit a form filled in after [`ActionResult::RequestForm`]. Fields
    /// arrive in the order they were requested.
    fn submit_form(
        &mut self,
        _action_id: &str,
        _item: &ResultItem,
        _fields: &[FormField],
    ) -> ActionResult {
        ActionResult::Done
    }
}
