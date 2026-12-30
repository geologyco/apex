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
mod settings;
#[cfg(test)]
mod tests;

use crate::config::Config;
use crate::config::{same_path, source_dir};
use crate::editor::{Edit, FormEntry, Motion, TextField};
use crate::frecency::{self, Frecency};
use crate::plugin::{
    Action, ActionResult, Aliases, Argument, FormField, NO_RESULTS, Note, Plugin, ResultItem,
    ShellCommand, Stock,
};
use crate::scene::{Band, Frame, InputHit, Look, PanelHit, PanelView, Renderer};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Hard cap on materialised rows. Generous: the default list holds every
/// installed app, and the list scrolls. Plugins already build a `ResultItem`
/// per match before this is applied, so raising it costs nothing per
/// keystroke.
pub const MAX_RESULTS: usize = 400;

/// Most-used entries offered under "Suggestions" before the full list.
const MAX_SUGGESTIONS: usize = 5;

const SUGGESTIONS: &str = "Suggestions";
const COMMANDS: &str = "Commands";
const PINNED_TITLE: &str = "Pinned";

/// Config section holding hidden `plugin/payload` keys.
const HIDDEN: &str = "hidden";

/// The same for entries pinned to the top of the default list, in order.
const PINNED: &str = "pinned";

// Shell-level action ids. Double underscores keep them clear of the plain
// identifiers plugins use.
const ACTION_HIDE: &str = "__hide";
const ACTION_UNHIDE: &str = "__unhide";
const ACTION_REMOVE_SOURCE: &str = "__remove_source";
/// The same as pressing Enter on the row, where no plugin has a name for it.
const ACTION_ENTER: &str = "__enter";
const ACTION_SOURCE_OFF: &str = "__source_off";
const ACTION_SOURCE_ON: &str = "__source_on";
const ACTION_SET_ALIAS: &str = "__set_alias";
const ACTION_REMOVE_ALIAS: &str = "__remove_alias";
const ACTION_PIN: &str = "__pin";
const ACTION_UNPIN: &str = "__unpin";

/// Length of the summon animation. Short enough that typing straight
/// after the hotkey never feels held up - input is live from frame one.
pub const FADE: Duration = Duration::from_millis(110);
/// How opaque the window is as that begins.
pub const FADE_FROM: f32 = 0.6;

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
        "system" => "System Commands".into(),
        "windows" => "Window Switcher".into(),
        "clipboard" => "Clipboard History".into(),
        "calculator" => "Calculator".into(),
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
#[derive(PartialEq, Clone)]
pub enum Listing {
    Normal,
    /// Hidden entries only, so they can be restored.
    Hidden,
    /// Configured source folders, so they can be removed.
    Sources,
    /// Every source and its items, each with an on/off state.
    Manage,
    /// Apex's settings, each with its value.
    Settings,
    /// A plugin's own list: the one that its item `payload` opens (see
    /// [`Plugin::has_view`]).
    View {
        plugin: &'static str,
        payload: Arc<str>,
        title: Arc<str>,
    },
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
    /// Which no Mac has.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Insert,
    /// A letter pressed with Ctrl, or with Command on a Mac, in lower case.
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
    /// Put this on the clipboard, and hide: it is what apex was opened for.
    Take(String),
    /// Insert the clipboard's text, as an [`Edit::Text`].
    Paste,
}

pub struct App {
    pub mode: Mode,
    /// Made for the first frame. While the window is hidden only the fonts
    /// are left of it (see [`Self::dismissed`]).
    pub renderer: Option<Renderer>,
    /// Its colours and font. The window sets `translucent` and `dark` in it.
    pub look: Look,
    /// Play the short fade-in when summoned.
    pub animate: bool,
    /// `[appearance] theme` pinned to dark (`Some(true)`) or light; `None`
    /// follows Windows' setting for apps, re-read on every show.
    pub forced_dark: Option<bool>,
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
    /// What to say when there are no rows.
    note: Note,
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
    /// `plugin/payload` keys of the entries pinned to the top.
    pinned: Vec<String>,
    /// The `[aliases]` table, which every plugin with aliases ranks by.
    aliases: Aliases,
    listing: Listing,
    folder_icon: Option<Arc<crate::plugin::Icon>>,
    /// Launch history, applied across all plugins. Lives here rather than in
    /// any one plugin: ranking by past use is a property of the shell, so
    /// every plugin gets it without reimplementing it.
    frecency: Frecency,
}

impl App {
    /// Apex as the config has it.
    pub fn new(config: &Config) -> Self {
        let mut app = Self::bare(config);
        app.read_plugins(config);
        app
    }

    /// Apex without its plugins, which the tests put their own in place of.
    pub fn bare(config: &Config) -> Self {
        let mut app = Self {
            mode: Mode::Search,
            renderer: None,
            look: Look::default(),
            animate: false,
            forced_dark: None,
            summon: None,
            dpi: 96.0,
            query: TextField::default(),
            args: ArgInput::default(),
            caret_visible: true,
            plugins: Vec::new(),
            results: Vec::new(),
            selected: 0,
            sections: Vec::new(),
            dimmed: Vec::new(),
            note: NO_RESULTS,
            scroll: 0.0,
            scroll_drag: None,
            pointer: None,
            actions_return: None,
            hidden: Hidden::new(config.list_values(HIDDEN)),
            pinned: config.list_values(PINNED),
            aliases: Aliases::new(config.aliases_map()),
            listing: Listing::Normal,
            folder_icon: None,
            frecency: Frecency::load(),
        };
        app.read_appearance(config);
        app
    }

    /// Have the plugins that are on in the config. Those that were on before
    /// stay as they are.
    fn read_plugins(&mut self, config: &Config) {
        let mut old = std::mem::take(&mut self.plugins);
        for (id, build) in crate::plugins::ALL {
            if config.plugin_enabled(id) {
                let at = old.iter().position(|p| p.id() == id);
                self.plugins.push(match at {
                    Some(i) => old.swap_remove(i),
                    None => build(config, &self.aliases),
                });
            }
        }
    }

    /// Take in `[appearance]` and `[theme.*]`, but for the backdrop, which is
    /// the window's to set up.
    fn read_appearance(&mut self, config: &Config) {
        // Off by default: an instant, snappy show reads as faster than any
        // open animation, however short. Opt in with the config key.
        self.animate = config.flag("appearance", "animation", false);
        self.forced_dark = match config.string("appearance", "theme") {
            Some(t) if t.eq_ignore_ascii_case("dark") => Some(true),
            Some(t) if t.eq_ignore_ascii_case("light") => Some(false),
            _ => None,
        };
        self.look.read(config);
        // It keeps the old font; the next frame makes another.
        self.renderer = None;
    }

    /// Reload everything from disk - every plugin, the appearance, and the
    /// hidden set, since hand-edits to `[hidden]` count as config too - and
    /// return to the default list. Behind both `Apex: Reload` and the tray's
    /// Reload, so a config edit made to recover from an over-eager "Turn Off"
    /// takes effect either way. What is the window's is left for it to do
    /// (see [`ShellCommand::Settings`]).
    pub fn reload(&mut self) {
        self.mode = Mode::Search;
        // A quicklink's link may have changed, and with it what it asks for.
        self.args = ArgInput::default();
        let config = Config::load();
        self.aliases.reload(config.aliases_map());
        for p in &mut self.plugins {
            p.refresh();
        }
        self.read_plugins(&config);
        self.read_appearance(&config);
        crate::setup::ensure(&config);
        self.hidden = Hidden::new(config.list_values(HIDDEN));
        self.pinned = config.list_values(PINNED);
        self.leave_listing();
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
    ///
    /// False when it came out as it was, so what was drawn of it still holds.
    pub fn refresh_on_show(&mut self) -> bool {
        self.pointer = None;
        for p in &mut self.plugins {
            p.summoned();
        }
        let rows = std::mem::take(&mut self.results);
        let sections = std::mem::take(&mut self.sections);
        self.refresh_results();
        rows != self.results || sections != self.sections
    }

    /// The window is gone: the next summon starts afresh, and only what it
    /// would have to wait for stays in memory.
    pub fn dismissed(&mut self) {
        self.pointer = None;
        self.scrollbar_release();
        self.summon = None;
        self.clear_query();
        if let Some(renderer) = &mut self.renderer {
            renderer.canvas.rest();
        }
    }

    /// Get the renderer, creating it if needed.
    pub fn ensure_renderer(&mut self) -> Option<&mut Renderer> {
        if self.renderer.is_none() {
            match Renderer::new(&self.look) {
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

    /// Whether some plugin wants to hear of what is copied.
    pub fn watches_clipboard(&self) -> bool {
        let id = crate::plugins::clipboard::ID;
        self.plugins.iter().any(|p| p.id() == id)
    }

    /// Text was put on the clipboard, by any program. Only for when
    /// [`Self::watches_clipboard`].
    pub fn copied(&mut self, text: &str) {
        for p in &mut self.plugins {
            p.copied(text);
        }
    }

    /// How opaque to draw the window right now: less than fully only while
    /// the summon animation runs. macOS fades a window by itself.
    #[cfg(not(target_os = "macos"))]
    pub fn opacity(&mut self) -> f32 {
        let Some(started) = self.summon else {
            return 1.0;
        };
        let t = started.elapsed().div_duration_f32(FADE).min(1.0);
        if t >= 1.0 {
            self.summon = None;
        }
        // Eased, so the motion settles rather than stops.
        1.0 - (1.0 - FADE_FROM) * (1.0 - t) * (1.0 - t) * (1.0 - t)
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
            look: &self.look,
            view: match &self.listing {
                Listing::View { title, .. } => Some(title),
                Listing::Settings => Some("Settings"),
                _ => None,
            },
            query: &self.query,
            args: self.arg_fields(),
            arg_focus: self.arg_focus(),
            caret_visible: self.caret_visible,
            results: &self.results,
            selected: self.selected,
            sections: &self.sections,
            dimmed: &self.dimmed,
            note: &self.note,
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
        if self.listing == Listing::Settings {
            return self.change_setting();
        }
        if self.open_view() {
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
