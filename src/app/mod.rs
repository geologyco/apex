//! Application state: query text, caret, plugins, current results, the
//! selected row's argument fields, and the UI mode (search / actions panel /
//! one-line text input) - and what each key and click does to it. The
//! windows only say which key or where, so apex behaves alike on every
//! system.

mod fields;
mod keys;
mod list;
mod panel;
mod pointer;
#[cfg(test)]
mod tests;

use crate::config::{same_path, source_dir};
use crate::editor::{Edit, FormEntry, Motion, TextField};
use crate::frecency::{self, Frecency};
use crate::plugin::{
    Action, ActionResult, Argument, FormField, Plugin, ResultItem, ShellCommand, Stock,
};
use crate::scene::{Band, Frame, InputHit, PanelHit, PanelView, Renderer};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Hard cap on materialised rows. Generous: the default list holds every
/// installed app, and the list scrolls. Plugins already build a `ResultItem`
/// per match before this is applied, so raising it costs nothing per
/// keystroke.
pub const MAX_RESULTS: usize = 400;

/// Most-used entries offered under "Suggestions" before the full list.
const MAX_SUGGESTIONS: usize = 5;

const SUGGESTIONS: &str = "Suggestions";
const COMMANDS: &str = "Commands";

/// Config section holding hidden `plugin/payload` keys.
const HIDDEN: &str = "hidden";

// Shell-level action ids. Double underscores keep them clear of the plain
// identifiers plugins use.
const ACTION_HIDE: &str = "__hide";
const ACTION_UNHIDE: &str = "__unhide";
const ACTION_REMOVE_SOURCE: &str = "__remove_source";
const ACTION_TOGGLE: &str = "__toggle";
const ACTION_SOURCE_OFF: &str = "__source_off";
const ACTION_SOURCE_ON: &str = "__source_on";

/// Length of the summon animation. Short enough that typing straight
/// after the hotkey never feels held up - input is live from frame one.
const SUMMON_MS: f32 = 110.0;

/// Owner of rows the shell builds itself, which no plugin can activate.
const SHELL: &str = "__shell";

/// The application plugin, whose catalogue the sources view splits per
/// source folder.
const SEARCH: &str = "search";

/// Entries that must always stay reachable: the commands that open the
/// Hidden and Sources views. Without them, turning something off could not
/// be undone from inside apex.
const PROTECTED: [(&str, &str); 2] = [("commands", "manage"), ("commands", "hidden")];

/// The entries the user has hidden: payloads, by the plugin they are of.
/// Nested, so that looking one up - for every row, on every keystroke -
/// allocates nothing.
///
/// In the config they are `plugin/payload`, which is safe to split at the
/// first `/`: plugin ids are bare words.
#[derive(Default)]
struct Hidden(HashMap<String, HashSet<String>>);

impl Hidden {
    fn new(keys: impl IntoIterator<Item = String>) -> Self {
        let mut hidden = Self::default();
        for key in keys {
            if let Some((plugin, payload)) = key.split_once('/') {
                hidden.set(plugin, payload, true);
            }
        }
        hidden
    }

    fn has(&self, plugin: &str, payload: &str) -> bool {
        self.0.get(plugin).is_some_and(|p| p.contains(payload))
    }

    /// Hide an entry, or show it again. The [`PROTECTED`] stay.
    fn set(&mut self, plugin: &str, payload: &str, hide: bool) {
        if !hide {
            if let Some(payloads) = self.0.get_mut(plugin) {
                payloads.remove(payload);
            }
        } else if !PROTECTED.contains(&(plugin, payload)) {
            let payloads = self.0.entry(plugin.to_string()).or_default();
            payloads.insert(payload.to_string());
        }
    }

    /// As they are in the config, in order.
    fn keys(&self) -> Vec<String> {
        let payloads = |(plugin, payloads): (&String, &HashSet<String>)| {
            let key = |payload| format!("{plugin}/{payload}");
            payloads.iter().map(key).collect::<Vec<_>>()
        };
        let mut keys: Vec<String> = self.0.iter().flat_map(payloads).collect();
        keys.sort();
        keys
    }
}

/// Heading for a plugin's items in the sources view.
fn source_name(id: &str) -> Cow<'static, str> {
    match id {
        SEARCH => "Applications".into(),
        "commands" => "Apex Commands".into(),
        "quicklinks" => "Quicklinks".into(),
        "scripts" => "Scripts".into(),
        other => other.to_string().into(),
    }
}

/// Whether `path` is a file directly inside `folder`. Exact parent, not a
/// prefix: source folders are scanned one level deep, so a nested source
/// (`D:\Tools` and `D:\Tools\Sub`) must keep its own entries under its own
/// heading.
fn in_folder(path: &str, folder: &str) -> bool {
    let seps: &[char] = &['\\', '/'];
    let folder = folder.trim_end_matches(seps);
    std::path::Path::new(path)
        .parent()
        .and_then(|p| p.to_str())
        .is_some_and(|parent| same_path(parent.trim_end_matches(seps), folder))
}

/// The last component of a folder path, for its heading.
fn folder_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .to_string()
}

/// Which catalogue the result list is showing.
#[derive(PartialEq, Clone, Copy)]
pub enum Listing {
    Normal,
    /// Hidden entries only, so they can be restored.
    Hidden,
    /// Configured source folders, so they can be removed.
    Sources,
    /// Every source and its items, each with an on/off state.
    Manage,
}

pub enum Mode {
    Search,
    Actions {
        actions: Vec<Action>,
        selected: usize,
    },
    TextInput {
        prompt: String,
        action_id: &'static str,
        buffer: TextField,
    },
    Form {
        title: String,
        action_id: &'static str,
        fields: Vec<FormEntry>,
        focused: usize,
    },
}

/// The selected row's arguments, typed into fields after the query - the
/// way Raycast takes a command's arguments in its search bar.
#[derive(Default)]
struct ArgInput {
    /// The row they belong to, as `(plugin, payload)`.
    owner: Option<(&'static str, Arc<str>)>,
    /// What its plugin asked for.
    specs: Vec<Argument>,
    /// One per spec: its name as the label, which is drawn as the
    /// placeholder, and what has been typed.
    fields: Vec<FormEntry>,
    /// The field with the caret; `None` while the query has it.
    focus: Option<usize>,
}

/// A key that does something other than type text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Escape,
    Enter,
    Tab,
    Up,
    Down,
    PageUp,
    PageDown,
    Left,
    Right,
    Home,
    End,
    Delete,
    Insert,
    /// A letter pressed with Ctrl, in lower case.
    Ctrl(char),
}

/// What the window should do after a key, a click or a mode-level operation.
#[derive(PartialEq, Debug)]
pub enum UiOutcome {
    Stay,
    Hide,
    /// Something only the window can do: quit, restart, toggle the tray.
    Shell(ShellCommand),
    /// Put this on the clipboard.
    Copy(String),
    /// Insert the clipboard's text, as an [`Edit::Text`].
    Paste,
}

pub struct App {
    pub mode: Mode,
    /// Present only while the window is visible; dropped on hide so the
    /// process returns to baseline memory. Recreated lazily (~1ms) on show.
    pub renderer: Option<Renderer>,
    /// Whether the desktop compositor is blurring what is behind the
    /// window, in which case the background is painted as a tint rather
    /// than solid.
    pub translucent: bool,
    /// Play the short fade-in when summoned.
    pub animate: bool,
    /// `[appearance] theme` pinned to dark (`Some(true)`) or light; `None`
    /// follows Windows' setting for apps, re-read on every show.
    pub forced_dark: Option<bool>,
    /// Palette in use for the current show.
    pub dark: bool,
    /// `[appearance] opacity` override for the tint strength over the blur,
    /// if the user set one; otherwise the palette's own value is used.
    pub tint: Option<f32>,
    /// When the current summon animation started, until it has finished.
    pub summon: Option<std::time::Instant>,
    /// DPI of the monitor the window was summoned on. Everything is laid
    /// out in DIPs and converted with this at present time.
    pub dpi: f32,
    pub query: TextField,
    /// The selected row's argument fields, after the query.
    args: ArgInput,
    pub caret_visible: bool,
    pub plugins: Vec<Box<dyn Plugin>>,
    pub results: Vec<ResultItem>,
    pub selected: usize,
    /// `(first row index, heading)`. Only the default list is sectioned; a
    /// typed query is one ranked list, so headings would be arbitrary.
    pub sections: Vec<(usize, Cow<'static, str>)>,
    /// Per row, whether it is turned off (sources view only; empty
    /// elsewhere). Drawn faded.
    pub dimmed: Vec<bool>,
    /// List scroll offset in DIPs.
    pub scroll: f32,
    /// A scrollbar-thumb drag in progress: the pointer's offset from the
    /// thumb's top edge, in DIPs, so the thumb follows without jumping.
    pub scroll_drag: Option<f32>,
    /// Where the pointer was last seen since the window came up.
    pointer: Option<(f32, f32)>,
    /// The actions panel to go back to when a form or prompt it opened is
    /// cancelled, so Esc steps back one level instead of closing everything.
    /// `None` when the panel was opened some other way (Enter on a row).
    actions_return: Option<(Vec<Action>, usize)>,
    /// Filtered out of every listing, here rather than per-plugin so one
    /// action covers them all.
    hidden: Hidden,
    listing: Listing,
    folder_icon: Option<Arc<crate::plugin::Icon>>,
    /// Launch history, applied across all plugins. Lives here rather than in
    /// any one plugin: ranking by past use is a property of the shell, so
    /// every plugin gets it without reimplementing it.
    frecency: Frecency,
}

impl App {
    pub fn new(plugins: Vec<Box<dyn Plugin>>, config: &crate::config::Config) -> Self {
        let mut app = Self {
            mode: Mode::Search,
            renderer: None,
            translucent: false,
            animate: false,
            forced_dark: None,
            dark: true,
            tint: None,
            summon: None,
            dpi: 96.0,
            query: TextField::default(),
            args: ArgInput::default(),
            caret_visible: true,
            plugins,
            results: Vec::new(),
            selected: 0,
            sections: Vec::new(),
            dimmed: Vec::new(),
            scroll: 0.0,
            scroll_drag: None,
            pointer: None,
            actions_return: None,
            hidden: Hidden::new(config.list_values(HIDDEN)),
            listing: Listing::Normal,
            folder_icon: None,
            frecency: Frecency::load(),
        };
        app.read_appearance(config);
        app
    }

    /// Take in `[appearance]`, but for the backdrop, which is the window's to
    /// set up. Another theme shows from the next summon on.
    fn read_appearance(&mut self, config: &crate::config::Config) {
        // Off by default: an instant, snappy show reads as faster than any
        // open animation, however short. Opt in with the config key.
        self.animate = config.flag("appearance", "animation", false);
        self.forced_dark = match config.string("appearance", "theme") {
            Some(t) if t.eq_ignore_ascii_case("dark") => Some(true),
            Some(t) if t.eq_ignore_ascii_case("light") => Some(false),
            _ => None,
        };
        self.tint = config.float("appearance", "opacity");
        // It keeps the old ones; the next frame makes another.
        self.renderer = None;
    }

    /// Reload everything from disk - every plugin, the appearance, and the
    /// hidden set, since hand-edits to `[hidden]` count as config too - and
    /// return to the default list. Behind both `Apex: Reload` and the tray's
    /// Reload, so a config edit made to recover from an over-eager "Turn Off"
    /// takes effect either way.
    pub fn reload(&mut self) {
        self.mode = Mode::Search;
        // A quicklink's link may have changed, and with it what it asks for.
        self.args = ArgInput::default();
        for p in &mut self.plugins {
            p.refresh();
        }
        let config = crate::config::Config::load();
        self.read_appearance(&config);
        self.hidden = Hidden::new(config.list_values(HIDDEN));
        self.listing = Listing::Normal;
        // Clear back to the default list: the reload is otherwise invisible,
        // since the query still matches the command row.
        self.query.clear();
        self.refresh_results();
    }

    /// Rebuild the most-used list just before the window appears.
    ///
    /// Not done in [`App::new`]: at startup the app index is still loading on
    /// its background thread, so a list built then would be empty and would
    /// stay empty until the first hide.
    pub fn refresh_on_show(&mut self) {
        self.pointer = None;
        if self.query.is_empty() {
            self.refresh_results();
        }
    }

    /// Get the renderer, creating it if needed (first show or after hide).
    pub fn ensure_renderer(&mut self) -> Option<&mut Renderer> {
        if self.renderer.is_none() {
            match Renderer::new(self.translucent, self.dark, self.tint) {
                Ok(r) => self.renderer = Some(r),
                Err(e) => {
                    crate::dlog!("renderer creation failed: {e}");
                    return None;
                }
            }
        }
        self.renderer.as_mut()
    }

    /// Something the list draws from was read anew on another thread: show
    /// it. Not under an open panel, which belongs to the row it was opened
    /// on.
    pub fn list_changed(&mut self) {
        if matches!(self.mode, Mode::Search) {
            self.requery();
        }
    }

    /// How opaque to draw the window right now: less than fully only while
    /// the summon animation runs.
    pub fn opacity(&mut self) -> f32 {
        let Some(started) = self.summon else {
            return 1.0;
        };
        let t = (started.elapsed().as_millis() as f32 / SUMMON_MS).min(1.0);
        if t >= 1.0 {
            self.summon = None;
        }
        // Eased, so the motion settles rather than stops.
        0.6 + 0.4 * (1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t))
    }

    /// The open panel, as it is drawn and clicked.
    fn panel(&self) -> Option<PanelView<'_>> {
        match &self.mode {
            Mode::Search => None,
            Mode::Actions { actions, selected } => Some(PanelView::Actions {
                actions,
                selected: *selected,
            }),
            Mode::TextInput { prompt, buffer, .. } => Some(PanelView::TextInput { prompt, buffer }),
            Mode::Form {
                title,
                fields,
                focused,
                ..
            } => Some(PanelView::Form {
                title,
                fields,
                focused: *focused,
            }),
        }
    }

    /// The part of the window that has the caret, all of which its blinking
    /// changes. `None` while there is nothing to type in.
    pub fn caret_band(&self) -> Option<Band> {
        match self.panel() {
            None => Some(Band {
                top: 0.0,
                bottom: crate::scene::INPUT_H,
            }),
            Some(PanelView::Actions { .. }) => None,
            Some(panel) => Some(crate::scene::panel_band(&panel, self.content_height())),
        }
    }

    /// Everything there is to draw.
    pub fn frame(&self) -> Frame<'_> {
        Frame {
            query: &self.query,
            args: self.arg_fields(),
            arg_focus: self.arg_focus(),
            caret_visible: self.caret_visible,
            results: &self.results,
            selected: self.selected,
            sections: &self.sections,
            dimmed: &self.dimmed,
            enter_hint: self.enter_hint(),
            scroll: self.scroll,
            panel: self.panel(),
        }
    }

    /// Forget all launch history, in memory and on disk, and show the result.
    fn clear_history(&mut self) {
        self.frecency = Frecency::default();
        self.frecency.save(frecency::now());
        self.query.clear();
        self.refresh_results();
    }

    /// Record the selected result as launched and persist immediately - the
    /// window is about to disappear, and a lost update would be invisible.
    fn record_launch(&mut self) {
        let Some(item) = self.results.get(self.selected) else {
            return;
        };
        let now = frecency::now();
        self.frecency.record(item.plugin, &item.payload, now);
        self.frecency.save(now);
    }

    /// Activate the selected result (Enter). Now that `activate` returns an
    /// [`ActionResult`], this is exactly the panel-action path: dispatch to
    /// the owning plugin, then apply the outcome - which is also what records
    /// the launch, so Enter and Ctrl+K > Open stay consistent by construction.
    pub fn activate_selected(&mut self) -> UiOutcome {
        // A panel opened by Enter has no actions panel behind it.
        self.actions_return = None;
        // In the sources view Enter flips the row; nothing is launched.
        if self.listing == Listing::Manage {
            self.toggle_selected();
            return UiOutcome::Stay;
        }
        let args = self.arg_values();
        let result = self.dispatch(|p, item| p.activate(item, &args));
        self.apply(result)
    }

    /// Window content height in logical DIPs for the current results.
    ///
    /// A form panel is taller than the actions panel and can exceed the
    /// result list, so the window grows to fit it rather than clipping.
    pub fn content_height(&self) -> f32 {
        let base = crate::scene::content_height();
        match &self.mode {
            Mode::Form { fields, .. } => base.max(crate::scene::form_window_height(fields.len())),
            _ => base,
        }
    }
}
