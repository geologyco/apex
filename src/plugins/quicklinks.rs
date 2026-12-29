//! Quicklinks: user-defined links, paths and commands, opened by name.
//!
//! Each one is a sub-table in the config file:
//!
//! ```toml
//! [quicklinks.github]
//! name = 'Search GitHub'
//! link = 'https://github.com/search?q={argument name="query"}'
//! open_with = 'chrome'          # optional
//! ```
//!
//! A placeholder in the link makes it take an argument, typed into a field
//! after the query once the quicklink is selected, the way Raycast does it.
//! Raycast's spelling works - `{argument name="query" default="rust"}`, with
//! its modifiers (`| raw`) - and so does apex's original bare `{query}`. The
//! value is substituted in, percent-encoded when the link is a URL. That
//! single mechanism covers both web search and plain bookmarks.
//!
//! A link to a script runs it, with whatever follows its path as the
//! script's arguments (see [`crate::script`]):
//!
//! ```toml
//! [quicklinks.deploy]
//! name = 'Deploy'
//! link = '~\scripts\deploy.ps1 -Env {argument name="env" default="staging"}'
//! window = 'keep'               # optional: 'hidden' (default), 'keep', 'close'
//! ```
//!
//! A path may start with `~` and use `%NAME%` environment variables, so one
//! config can serve machines whose user folders differ.
//!
//! Quicklinks are created and edited from inside apex, which rewrites only
//! the relevant `[quicklinks.*]` block - the rest of the file, comments
//! included, is untouched. They live in the roaming config rather than in
//! machine-local state because links and paths are portable across machines.

use std::collections::HashMap;
use std::sync::Arc;

use crate::config;
use crate::fuzzy;
use crate::icon;
use crate::plugin::{
    Action, ActionResult, Aliases, Argument, FormField, Icon, Plugin, ResultItem, Stock,
};
use crate::script::{self, Window};

use super::template::{ScriptLink, Template};

pub const ID: &str = "quicklinks";

/// Label of the synthetic row that opens the create form. Matched fuzzily
/// like any other entry, so "create", "quicklink" and "cql" all find it.
const CREATE_LABEL: &str = "Create Quicklink";

/// Payload of that row. Slugs are sanitised to `a-z 0-9 - _ .`, so a leading
/// `!` can never collide with a real one.
const CREATE_PAYLOAD: &str = "!create";

/// The form's link field. The label is the one place the placeholder
/// syntax is visible from inside apex.
const LINK_LABEL: &str = "Link  \u{b7}  include {argument} to take input";

/// The form's window field, which only a script link uses.
const WINDOW_LABEL: &str = "Script window (optional): hidden, keep or close";

/// Score boost for an exact alias hit; large enough to always rank first
/// (the same figure the application plugin uses).
const ALIAS_BOOST: i32 = 2000;

struct Entry {
    /// Config section suffix, and the payload. Stable across renames so
    /// launch history survives editing the name.
    slug: String,
    name: String,
    link: String,
    open_with: String,
    /// The `window` setting as written, for a script link. Kept verbatim so
    /// the edit form shows what the file says, even if it is not valid.
    window: String,
    name_folded: Vec<char>,
    bonus: Vec<i32>,
    icon: Option<Arc<Icon>>,
}

impl Entry {
    fn new(
        slug: String,
        name: String,
        link: String,
        open_with: String,
        window: String,
        icon: Option<Arc<Icon>>,
    ) -> Self {
        Self {
            name_folded: fuzzy::fold_case(&name),
            bonus: fuzzy::bonuses(&name),
            slug,
            name,
            link,
            open_with,
            window,
            icon,
        }
    }

    /// Where the script is, when the link runs one. With `open_with` set the
    /// script is opened by that program instead - in an editor, say.
    fn script(&self, template: &Template) -> Option<ScriptLink> {
        if self.open_with.is_empty() {
            template.script()
        } else {
            None
        }
    }

    fn runs_script(&self) -> bool {
        self.script(&Template::parse(&self.link)).is_some()
    }

    /// The window a script runs with. A setting apex cannot read means the
    /// default, not a refusal to run.
    fn window(&self) -> Window {
        Window::parse(&self.window).unwrap_or_else(|| {
            crate::dlog!(
                "quicklinks: {}: unknown window {:?}",
                self.slug,
                self.window
            );
            Window::default()
        })
    }

    fn item(&self, alias: Option<&str>, score: i32) -> ResultItem {
        ResultItem {
            plugin: ID,
            title: self.name.clone(),
            badge: alias.map(str::to_string),
            category: String::new(),
            subtitle: "Quicklink".to_string(),
            payload: self.slug.clone(),
            score,
            icon: self.icon.clone(),
        }
    }
}

/// Stock icons, extracted at most once each and shared by `Arc` across every
/// quicklink that uses them.
#[derive(Default)]
struct IconCache(HashMap<Stock, Option<Arc<Icon>>>);

impl IconCache {
    fn get(&mut self, which: Stock) -> Option<Arc<Icon>> {
        self.0
            .entry(which)
            .or_insert_with(|| icon::stock(which).map(Arc::new))
            .clone()
    }
}

/// Which stock icon suits a link. Deliberately does not extract the target's
/// real icon: that needs shell COM calls, and this runs on the UI thread
/// during startup, before there is a message pump to service them.
fn icon_for(link: &str) -> Stock {
    if link.contains("://") {
        Stock::Internet
    } else if std::path::Path::new(&config::expand_path(link)).is_dir() {
        Stock::Folder
    } else {
        Stock::Script
    }
}

pub struct Quicklinks {
    entries: Vec<Entry>,
    /// Precomputed match data for [`CREATE_LABEL`], so the synthetic row
    /// costs no allocation per keystroke.
    create_folded: Vec<char>,
    create_bonus: Vec<i32>,
    icons: IconCache,
    /// The `[aliases]` table, one instance shared with the application
    /// plugin. An entry is ours when its target is one of our slugs (a slug
    /// never looks like an app id); the table keeps one alias per target.
    aliases: Aliases,
}

impl Quicklinks {
    pub fn new(subtables: Vec<(String, HashMap<String, String>)>, aliases: Aliases) -> Self {
        let mut icons = IconCache::default();
        let mut entries: Vec<Entry> = Vec::new();
        for (slug, kv) in subtables {
            let link = kv.get("link").map(|s| s.trim()).unwrap_or_default();
            if link.is_empty() {
                continue; // a quicklink with no target is not usable
            }
            let name = match kv.get("name").map(|s| s.trim()).filter(|s| !s.is_empty()) {
                Some(n) => n.to_string(),
                None => slug.clone(),
            };
            let open_with = kv.get("open_with").map(|s| s.trim()).unwrap_or_default();
            let window = kv.get("window").map(|s| s.trim()).unwrap_or_default();
            let art = icons.get(icon_for(link));
            entries.push(Entry::new(
                slug,
                name,
                link.to_string(),
                open_with.to_string(),
                window.to_string(),
                art,
            ));
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Self {
            entries,
            create_folded: fuzzy::fold_case(CREATE_LABEL),
            create_bonus: fuzzy::bonuses(CREATE_LABEL),
            icons,
            aliases,
        }
    }

    fn find(&self, slug: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.slug == slug)
    }

    /// The alias pointing at `slug`, if any.
    fn alias_of(&self, slug: &str) -> Option<String> {
        self.aliases.of(slug)
    }

    /// The row for an entry, alias pill included.
    fn make_item(&self, e: &Entry, score: i32) -> ResultItem {
        e.item(self.alias_of(&e.slug).as_deref(), score)
    }

    fn create_item(&mut self, score: i32) -> ResultItem {
        ResultItem {
            plugin: ID,
            title: CREATE_LABEL.to_string(),
            badge: None,
            category: String::new(),
            subtitle: "Quicklink".to_string(),
            payload: CREATE_PAYLOAD.to_string(),
            score,
            icon: self.icons.get(Stock::Internet),
        }
    }

    /// A slug that is not already taken, derived from the name.
    fn free_slug(&self, name: &str) -> String {
        let base = {
            let s = config::sanitize_key(name);
            if s.is_empty() { "link".to_string() } else { s }
        };
        if self.find(&base).is_none() {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|s| self.find(s).is_none())
            .unwrap_or(base)
    }

    fn form(title: &str, entry: Option<&Entry>, action_id: &'static str) -> ActionResult {
        let (name, link, open_with, window) = match entry {
            Some(e) => (
                e.name.as_str(),
                e.link.as_str(),
                e.open_with.as_str(),
                e.window.as_str(),
            ),
            None => ("", "", "", ""),
        };
        ActionResult::RequestForm {
            title: title.to_string(),
            action_id,
            fields: Self::fields(name, link, open_with, window),
        }
    }

    fn fields(name: &str, link: &str, open_with: &str, window: &str) -> Vec<FormField> {
        vec![
            FormField::new("Name", name),
            FormField::new(LINK_LABEL, link),
            FormField::new("Open with (optional)", open_with),
            FormField::new(WINDOW_LABEL, window),
        ]
    }

    /// Open a quicklink with what was typed for its arguments - or, while a
    /// required one is empty, ask for it instead. A link to a script runs
    /// it: in the quicklink's own window unless `window` overrides that, and
    /// as administrator with `admin`.
    fn run(
        &self,
        slug: &str,
        args: &[String],
        window: Option<Window>,
        admin: bool,
    ) -> ActionResult {
        let Some(e) = self.find(slug) else {
            return ActionResult::Done;
        };
        let template = Template::parse(&e.link);
        if template.missing(args) {
            return ActionResult::RequestArguments;
        }
        let started = match e.script(&template) {
            Some(link) => {
                let path = template.render(link.path.clone(), args, false, true);
                let argv = template.argv(link.args, args);
                script::run(&path, &argv, window.unwrap_or_else(|| e.window()), admin)
            }
            None => open(&template.fill(args), &e.open_with),
        };
        if started {
            ActionResult::Close
        } else {
            // Leave the window up: nothing ran.
            ActionResult::Done
        }
    }

    /// Write a quicklink to memory and to the config file.
    fn save(
        &mut self,
        slug: String,
        name: String,
        link: String,
        open_with: String,
        window: String,
    ) {
        config::upsert_quicklink_file(
            &slug,
            &[
                ("name", &name),
                ("link", &link),
                ("open_with", &open_with),
                ("window", &window),
            ],
        );
        let art = self.icons.get(icon_for(&link));
        let entry = Entry::new(slug, name, link, open_with, window, art);
        match self.entries.iter().position(|e| e.slug == entry.slug) {
            Some(i) => self.entries[i] = entry,
            None => self.entries.push(entry),
        }
        self.entries.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

impl Plugin for Quicklinks {
    fn id(&self) -> &'static str {
        ID
    }

    fn refresh(&mut self) {
        // Cheap and synchronous: this is one small file, unlike the app scan.
        let cfg = config::Config::load();
        // The table is shared: reload it in place so the other plugin sees
        // the re-read too, then rebuild the entries around the same handle.
        self.aliases.reload(cfg.aliases_map());
        *self = Self::new(cfg.subtables(ID), self.aliases.clone());
    }

    fn query(&mut self, q: &str, out: &mut Vec<ResultItem>) {
        let query = fuzzy::fold_case(q);
        let query_str: String = query.iter().collect();
        for e in &self.entries {
            let alias = self.alias_of(&e.slug);
            let alias_hit = alias.as_deref() == Some(query_str.as_str());
            let fuzzy_score = fuzzy::score(&query, &e.name_folded, &e.bonus);
            if fuzzy_score.is_none() && !alias_hit {
                continue;
            }
            let score = fuzzy_score.unwrap_or(0) + if alias_hit { ALIAS_BOOST } else { 0 };
            out.push(e.item(alias.as_deref(), score));
        }
        if let Some(score) = fuzzy::score(&query, &self.create_folded, &self.create_bonus) {
            out.push(self.create_item(score));
        }
    }

    fn item_for(&mut self, payload: &str) -> Option<ResultItem> {
        self.find(payload).map(|e| self.make_item(e, 0))
    }

    fn browse(&mut self, limit: usize, out: &mut Vec<ResultItem>) {
        let mut added = 0;
        for e in &self.entries {
            if added == limit {
                break;
            }
            if out.iter().any(|i| i.plugin == ID && i.payload == e.slug) {
                continue;
            }
            out.push(self.make_item(e, 0));
            added += 1;
        }
    }

    fn arguments(&self, item: &ResultItem) -> Vec<Argument> {
        self.find(&item.payload)
            .map(|e| Template::parse(&e.link).arguments())
            .unwrap_or_default()
    }

    fn activate(&mut self, item: &ResultItem, args: &[String]) -> ActionResult {
        if item.payload == CREATE_PAYLOAD {
            return Self::form("New Quicklink", None, "create");
        }
        self.run(&item.payload, args, None, false)
    }

    fn actions(&self, item: &ResultItem) -> Vec<Action> {
        if item.payload == CREATE_PAYLOAD {
            return vec![Action {
                id: "create",
                label: CREATE_LABEL.to_string(),
            }];
        }
        // No "Create" here: that belongs to the create row, not to the
        // actions of an existing quicklink.
        let entry = self.find(&item.payload);
        let script = entry.is_some_and(Entry::runs_script);
        let mut actions = vec![Action {
            id: "open",
            label: if script { "Run" } else { "Open" }.to_string(),
        }];
        if script {
            // A script that runs unseen can still be watched, once.
            if entry.is_some_and(|e| e.window() != Window::Keep) {
                actions.push(Action {
                    id: "run_terminal",
                    label: "Run in Terminal".to_string(),
                });
            }
            actions.push(Action {
                id: "run_as_admin",
                label: "Run as Administrator".to_string(),
            });
        }
        actions.push(Action {
            id: "edit",
            label: "Edit Quicklink\u{2026}".to_string(),
        });
        actions.push(Action {
            id: "delete",
            label: "Delete Quicklink".to_string(),
        });
        if let Some(alias) = self.alias_of(&item.payload) {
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

    fn run_action(&mut self, action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        match action_id {
            "open" => self.run(&item.payload, args, None, false),
            "run_terminal" => self.run(&item.payload, args, Some(Window::Keep), false),
            "run_as_admin" => self.run(&item.payload, args, None, true),
            "create" => Self::form("New Quicklink", None, "create"),
            "edit" => match self.find(&item.payload) {
                Some(e) => Self::form("Edit Quicklink", Some(e), "edit"),
                None => ActionResult::Done,
            },
            "delete" => {
                config::remove_quicklink_file(&item.payload);
                self.entries.retain(|e| e.slug != item.payload);
                // Its alias would otherwise linger in the config, pointing
                // at nothing.
                if self.alias_of(&item.payload).is_some() {
                    self.aliases.remove(&item.payload);
                    config::remove_alias_file(&item.payload);
                }
                ActionResult::Done
            }
            "set_alias" => ActionResult::RequestText {
                prompt: format!("Alias for {}", item.title),
                action_id: "set_alias",
            },
            "remove_alias" => {
                self.aliases.remove(&item.payload);
                config::remove_alias_file(&item.payload);
                ActionResult::Done
            }
            _ => ActionResult::Done,
        }
    }

    fn submit_text(&mut self, action_id: &str, item: &ResultItem, text: &str) -> ActionResult {
        if action_id == "set_alias" {
            let alias = config::sanitize_key(text);
            if !alias.is_empty() {
                self.aliases.set(&alias, &item.payload);
                config::upsert_alias_file(&alias, &item.payload);
            }
        }
        ActionResult::Done
    }

    fn submit_form(
        &mut self,
        action_id: &str,
        item: &ResultItem,
        fields: &[FormField],
    ) -> ActionResult {
        let value = |i: usize| {
            fields
                .get(i)
                .map(|f| config::sanitize_value(&f.value))
                .unwrap_or_default()
        };
        let (name, link, open_with, window) = (value(0), value(1), value(2), value(3));
        // A quicklink with no target cannot do anything, and a window
        // setting apex cannot read would be quietly ignored. Reopen the form
        // carrying the entered values back, rather than writing a broken
        // entry or discarding what was typed.
        let problem = if link.is_empty() {
            Some("Link is required")
        } else if Window::parse(&window).is_none() {
            Some("Script window must be hidden, keep or close")
        } else {
            None
        };
        if let Some(title) = problem {
            return ActionResult::RequestForm {
                title: title.to_string(),
                action_id: if action_id == "edit" {
                    "edit"
                } else {
                    "create"
                },
                fields: Self::fields(&name, &link, &open_with, &window),
            };
        }
        let name = if name.is_empty() { link.clone() } else { name };
        // Written as apex spells it; the default is not written at all.
        let window = Window::parse(&window)
            .unwrap_or_default()
            .setting()
            .to_string();

        let slug = match action_id {
            // Reuse the existing slug so renaming preserves launch history.
            "edit" if self.find(&item.payload).is_some() => item.payload.clone(),
            _ => self.free_slug(&name),
        };
        self.save(slug, name, link, open_with, window);
        ActionResult::Done
    }
}

/// Hand the link to the shell, optionally through a specific program.
///
/// Routes through [`crate::launch::open`], so on Windows the link opens
/// unelevated even though apex is elevated - with `open_with` too, which goes
/// by way of the desktop's Explorer.
fn open(link: &str, open_with: &str) -> bool {
    let program = (!open_with.is_empty()).then_some(open_with);
    crate::launch::open(link, program)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(name: &str, required: bool) -> Argument {
        Argument {
            name: name.to_string(),
            required,
        }
    }

    fn ql(pairs: &[(&str, &[(&str, &str)])]) -> Quicklinks {
        Quicklinks::new(
            pairs
                .iter()
                .map(|(slug, kv)| {
                    (
                        slug.to_string(),
                        kv.iter()
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                            .collect(),
                    )
                })
                .collect(),
            Aliases::default(),
        )
    }

    #[test]
    fn an_alias_pins_a_quicklink_first_and_shows_as_its_badge() {
        let mut q = ql(&[
            (
                "gh",
                &[
                    ("name", "Search GitHub"),
                    ("link", "https://github.com/search?q={query}"),
                ],
            ),
            ("docs", &[("name", "Docs"), ("link", "https://docs.rs")]),
        ]);
        q.aliases.set("d", "docs");
        // The alias alone finds it, ranked above anything fuzzy.
        let mut out = Vec::new();
        q.query("d", &mut out);
        assert_eq!(out.first().map(|i| i.payload.as_str()), Some("docs"));
        assert!(out[0].score >= ALIAS_BOOST);
        assert_eq!(out[0].badge.as_deref(), Some("d"));
        // Actions: no "Create" on an existing quicklink; alias actions present.
        let item = q.item_for("docs").unwrap();
        let ids: Vec<&str> = q.actions(&item).iter().map(|a| a.id).collect();
        assert!(!ids.contains(&"create"));
        assert!(ids.contains(&"set_alias"));
        assert!(ids.contains(&"remove_alias"));
        let other = q.item_for("gh").unwrap();
        let ids: Vec<&str> = q.actions(&other).iter().map(|a| a.id).collect();
        assert!(
            !ids.contains(&"remove_alias"),
            "no alias, nothing to remove"
        );
    }

    #[test]
    fn the_alias_table_is_one_shared_source_of_truth() {
        // Both plugins get the same handle; a change through one is seen by
        // the other at once, and moving an alias takes it off its old target.
        let shared = Aliases::new(
            [("x".to_string(), "Some.App".to_string())]
                .into_iter()
                .collect(),
        );
        let other_view = shared.clone();
        shared.set("x", "docs");
        assert_eq!(other_view.of("docs").as_deref(), Some("x"));
        assert_eq!(other_view.of("Some.App"), None, "the app lost the alias");
        // A hand-written value in the section header's original casing still
        // resolves: targets compare case-insensitively.
        shared.set("gh", "GitHub");
        assert_eq!(shared.of("github").as_deref(), Some("gh"));
        shared.remove("GITHUB");
        assert_eq!(shared.of("github"), None);
    }

    #[test]
    fn opening_with_a_required_argument_empty_asks_for_it_instead() {
        let mut q = ql(&[(
            "gify",
            &[
                ("name", "Gify"),
                (
                    "link",
                    r#"https://giphy.com/search/{argument name="search"}"#,
                ),
            ],
        )]);
        let item = q.item_for("gify").unwrap();
        assert_eq!(q.arguments(&item), vec![arg("search", true)]);
        // Nothing typed: not opened, from Enter and the actions panel alike.
        assert!(matches!(
            q.activate(&item, &[String::new()]),
            ActionResult::RequestArguments
        ));
        assert!(matches!(
            q.run_action("open", &item, &[]),
            ActionResult::RequestArguments
        ));
        // The create row takes none.
        let create = q.create_item(0);
        assert!(q.arguments(&create).is_empty());
    }

    #[test]
    fn entries_without_a_link_are_dropped() {
        let q = ql(&[
            ("good", &[("name", "Good"), ("link", "https://x.dev")]),
            ("bad", &[("name", "Bad")]),
            ("blank", &[("name", "Blank"), ("link", "   ")]),
        ]);
        assert_eq!(q.entries.len(), 1);
        assert_eq!(q.entries[0].slug, "good");
    }

    #[test]
    fn name_falls_back_to_the_slug() {
        let q = ql(&[("my-link", &[("link", "https://x.dev")])]);
        assert_eq!(q.entries[0].name, "my-link");
    }

    #[test]
    fn query_matches_names_and_offers_the_create_row() {
        let mut q = ql(&[("gh", &[("name", "Search GitHub"), ("link", "https://g")])]);
        let mut out = Vec::new();
        q.query("github", &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].payload, "gh");

        out.clear();
        q.query("create", &mut out);
        assert!(out.iter().any(|i| i.payload == CREATE_PAYLOAD));

        out.clear();
        q.query("zzzz", &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn free_slug_avoids_collisions() {
        let q = ql(&[
            ("my-link", &[("link", "https://a")]),
            ("my-link-2", &[("link", "https://b")]),
        ]);
        assert_eq!(q.free_slug("My Link"), "my-link-3");
        assert_eq!(q.free_slug("Fresh One"), "fresh-one");
        // Nothing survives sanitising, so fall back to a usable stem.
        assert_eq!(q.free_slug("!!!"), "link");
    }

    #[test]
    fn browse_skips_what_history_already_placed() {
        let mut q = ql(&[
            ("a", &[("name", "A"), ("link", "https://a")]),
            ("b", &[("name", "B"), ("link", "https://b")]),
        ]);
        let mut out = vec![q.item_for("a").unwrap()];
        q.browse(8, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].payload, "b");
    }

    #[test]
    fn submitting_without_a_link_reopens_the_form_with_the_input_intact() {
        let mut q = ql(&[]);
        let item = q.create_item(0);
        let fields = [
            FormField::new("Name", "Half Typed"),
            FormField::new("Link", "  "),
            FormField::new("Open with (optional)", "chrome"),
        ];
        match q.submit_form("create", &item, &fields) {
            ActionResult::RequestForm { fields, .. } => {
                assert_eq!(fields[0].value, "Half Typed");
                assert_eq!(fields[2].value, "chrome");
            }
            _ => panic!("expected the form to reopen"),
        }
        assert!(q.entries.is_empty(), "nothing should have been saved");
    }

    #[test]
    fn browse_respects_the_limit() {
        let mut q = ql(&[
            ("a", &[("link", "https://a")]),
            ("b", &[("link", "https://b")]),
            ("c", &[("link", "https://c")]),
        ]);
        let mut out = Vec::new();
        q.browse(2, &mut out);
        assert_eq!(out.len(), 2);
    }

    #[test]
    #[cfg(not(windows))]
    fn a_link_that_nothing_opens_leaves_the_window_up() {
        let links = [
            ("app", ("open_with", "no-such-program-here")),
            ("script", ("link", "/etc/no-such-script-here.sh")),
        ];
        for (slug, (key, value)) in links {
            let mut q = ql(&[(slug, &[("link", "https://x.dev"), (key, value)])]);
            let item = q.item_for(slug).unwrap();
            assert!(
                matches!(q.activate(&item, &[]), ActionResult::Done),
                "{slug}"
            );
        }
    }

    #[test]
    fn a_script_quicklink_runs_and_offers_a_terminal_and_admin() {
        let mut q = ql(&[
            (
                "dns",
                &[("name", "Flush DNS"), ("link", r"~\s\flush-dns.ps1")],
            ),
            (
                "status",
                &[
                    ("name", "Status"),
                    ("link", r"C:\s\status.ps1"),
                    ("window", "keep"),
                ],
            ),
            (
                "editor",
                &[
                    ("name", "Edit"),
                    ("link", r"C:\s\x.ps1"),
                    ("open_with", "notepad"),
                ],
            ),
            (
                "web",
                &[("name", "Web"), ("link", "https://x.dev/install.sh")],
            ),
            (
                "odd",
                &[
                    ("name", "Odd"),
                    ("link", r"C:\s\odd.sh"),
                    ("window", "sometimes"),
                ],
            ),
        ]);
        let mut actions = |slug: &str| -> Vec<(&'static str, String)> {
            let item = q.item_for(slug).unwrap();
            q.actions(&item)
                .into_iter()
                .map(|a| (a.id, a.label))
                .collect()
        };
        let has = |list: &[(&str, String)], id: &str| list.iter().any(|(i, _)| *i == id);

        let dns = actions("dns");
        assert_eq!(dns[0], ("open", "Run".to_string()));
        assert!(has(&dns, "run_terminal") && has(&dns, "run_as_admin"));
        // Already in a terminal: no point offering one.
        let status = actions("status");
        assert!(!has(&status, "run_terminal") && has(&status, "run_as_admin"));
        // With open_with the script is opened, not run; a URL is a URL.
        for slug in ["editor", "web"] {
            let list = actions(slug);
            assert_eq!(list[0], ("open", "Open".to_string()), "{slug}");
            assert!(
                !has(&list, "run_terminal") && !has(&list, "run_as_admin"),
                "{slug}"
            );
        }

        assert_eq!(q.find("status").unwrap().window(), Window::Keep);
        assert_eq!(q.find("dns").unwrap().window(), Window::Hidden);
        // A setting apex cannot read runs with the default, not at all.
        assert_eq!(q.find("odd").unwrap().window(), Window::Hidden);
    }

    #[test]
    fn a_script_waits_for_its_required_arguments_from_every_action() {
        let mut q = ql(&[(
            "deploy",
            &[("link", r#"C:\s\deploy.ps1 -Env {argument name="env"}"#)],
        )]);
        let item = q.item_for("deploy").unwrap();
        assert_eq!(q.arguments(&item), vec![arg("env", true)]);
        assert!(matches!(
            q.activate(&item, &[String::new()]),
            ActionResult::RequestArguments
        ));
        for action in ["run_terminal", "run_as_admin"] {
            assert!(matches!(
                q.run_action(action, &item, &[]),
                ActionResult::RequestArguments
            ));
        }
    }

    #[test]
    fn the_form_carries_the_window_and_refuses_one_it_cannot_read() {
        let mut q = ql(&[(
            "s",
            &[("name", "S"), ("link", r"C:\s\x.ps1"), ("window", "close")],
        )]);
        let item = q.item_for("s").unwrap();
        match q.run_action("edit", &item, &[]) {
            ActionResult::RequestForm { fields, .. } => {
                assert_eq!(fields.len(), 4);
                assert_eq!(fields[3].value, "close");
            }
            _ => panic!("expected the edit form"),
        }
        // Reopens with what was typed, and saves nothing.
        let typed = Quicklinks::fields("S", r"C:\s\x.ps1", "", "sometimes");
        match q.submit_form("edit", &item, &typed) {
            ActionResult::RequestForm { title, fields, .. } => {
                assert!(title.contains("hidden, keep or close"), "{title}");
                assert_eq!(fields[1].value, r"C:\s\x.ps1");
                assert_eq!(fields[3].value, "sometimes");
            }
            _ => panic!("expected the form to reopen"),
        }
        assert_eq!(q.find("s").unwrap().window, "close");
    }
}
