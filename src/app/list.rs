//! Filling the list: ranking what the plugins found, the default list, and the
//! views that curate it.

use super::*;

impl App {
    /// Re-run the current query, staying on the same row while there still
    /// is one - or at the top, where the best match belongs.
    pub(super) fn requery(&mut self) {
        let (at, scroll) = (self.selected, self.scroll);
        let row = self
            .results
            .get(at)
            .filter(|_| at > 0)
            .map(|i| (i.plugin, i.payload.clone()));
        self.fill_results();
        self.selected = self
            .results
            .iter()
            .position(|i| {
                row.as_ref()
                    .is_some_and(|r| r.0 == i.plugin && r.1 == i.payload)
            })
            .unwrap_or(at)
            .min(self.results.len().saturating_sub(1));
        self.scroll = scroll;
        self.ensure_visible();
        self.sync_args();
    }

    /// Move selection by `delta`, clamped to the ends (no wrap-around), and
    /// scroll to keep it visible - Up on the first row stays put, Down on the
    /// last stays put, the way Raycast behaves.
    pub fn move_selection(&mut self, delta: i32) {
        if self.results.is_empty() {
            self.selected = 0;
            return;
        }
        let last = self.results.len() as i32 - 1;
        self.selected = (self.selected as i32 + delta).clamp(0, last) as usize;
        self.ensure_visible();
        self.sync_args();
    }

    /// Rebuild the list for the current query, select the top row, and
    /// bring up its argument fields.
    pub(super) fn refresh_results(&mut self) {
        self.fill_results();
        self.sync_args();
    }

    /// Point the argument fields at the selected row. Run whenever the
    /// results or the selection change; while the row - and what it asks
    /// for - stays the same it changes nothing, so typed values survive
    /// re-ranking as the query is edited. The sources view toggles rows
    /// rather than running them, so there nothing takes arguments.
    pub(super) fn sync_args(&mut self) {
        let item = match self.listing {
            Listing::Manage => None,
            _ => self.results.get(self.selected),
        };
        let specs = item
            .and_then(|item| {
                let plugin = self.plugins.iter().find(|p| p.id() == item.plugin)?;
                Some(plugin.arguments(item))
            })
            .unwrap_or_default();
        let owner = item.map(|i| (i.plugin, i.payload.clone()));
        if owner == self.args.owner && specs == self.args.specs {
            return;
        }
        self.args = ArgInput {
            fields: specs
                .iter()
                .map(|a| FormEntry {
                    label: a.name.clone(),
                    value: TextField::default(),
                })
                .collect(),
            specs,
            owner,
            focus: None,
        };
    }

    /// Rebuild the list for the current query with the top row selected.
    /// Callers that move the selection afterwards sync the argument fields
    /// themselves, once it has settled; syncing here would first throw away
    /// what was typed for a row that is about to be selected again.
    pub(super) fn fill_results(&mut self) {
        self.results.clear();
        self.sections.clear();
        self.dimmed.clear();
        self.selected = 0;
        self.scroll = 0.0;
        let now = frecency::now();

        // Typing leaves the hidden-entry view: it is a list to review, not
        // something to search within.
        if !self.query.is_empty() {
            self.listing = Listing::Normal;
        }
        match self.listing {
            Listing::Hidden => {
                self.fill_hidden();
                return;
            }
            Listing::Sources => {
                self.fill_sources();
                return;
            }
            Listing::Manage => {
                self.fill_manage();
                return;
            }
            Listing::Normal => {}
        }

        // Empty query: show the most-used entries instead of nothing. These
        // arrive already ranked, so they bypass the scoring sort below.
        if self.query.is_empty() {
            self.fill_default(now);
            return;
        }

        for p in &mut self.plugins {
            p.query(self.query.text(), &mut self.results);
        }
        self.drop_hidden();
        for item in &mut self.results {
            item.score += self.frecency.bonus(item.plugin, &item.payload, now);
        }
        crate::dlog!(
            "refresh: query='{}' -> {} results",
            self.query.text(),
            self.results.len()
        );
        self.results
            .sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        self.results.truncate(MAX_RESULTS);
    }

    /// Build the default list for an empty query: "Suggestions" from launch
    /// history, then "Commands" holding everything else.
    ///
    /// Suggestions is omitted entirely on a fresh install, or after the
    /// history is cleared - an empty heading is worse than no heading.
    /// Payloads whose plugin is gone, or whose target no longer exists, are
    /// skipped.
    pub(super) fn fill_default(&mut self, now: u64) {
        // Take more than needed and stop at the cap: hidden entries are
        // skipped, and they should not eat suggestion slots.
        for (plugin_id, payload) in self.frecency.top(MAX_RESULTS, now) {
            if self.results.len() == MAX_SUGGESTIONS {
                break;
            }
            if self.hidden.contains(&key(plugin_id, payload)) {
                continue;
            }
            let Some(p) = self.plugins.iter_mut().find(|p| p.id() == plugin_id) else {
                continue;
            };
            if let Some(item) = p.item_for(payload) {
                self.results.push(item);
            }
        }
        if !self.results.is_empty() {
            self.sections.push((0, SUGGESTIONS.into()));
        }

        // Everything else, in each plugin's own order. `browse` skips
        // payloads already placed above, so nothing appears twice.
        let commands_start = self.results.len();
        for p in &mut self.plugins {
            let free = MAX_RESULTS.saturating_sub(self.results.len());
            if free == 0 {
                break;
            }
            p.browse(free, &mut self.results);
        }
        // Safe to filter after recording the start: suggestions were already
        // filtered, so nothing before `commands_start` can be removed.
        self.drop_hidden();
        if self.results.len() > commands_start {
            self.sections.push((commands_start, COMMANDS.into()));
        }
        self.results.truncate(MAX_RESULTS);
    }

    pub(super) fn drop_hidden(&mut self) {
        if self.hidden.is_empty() {
            return;
        }
        let hidden = &self.hidden;
        self.results
            .retain(|i| !hidden.contains(&key(i.plugin, &i.payload)));
    }

    /// List the hidden entries so they can be restored.
    pub(super) fn fill_hidden(&mut self) {
        let mut keys: Vec<String> = self.hidden.iter().cloned().collect();
        keys.sort();
        for k in keys {
            let Some((plugin_id, payload)) = k.split_once('/') else {
                continue;
            };
            let Some(p) = self.plugins.iter_mut().find(|p| p.id() == plugin_id) else {
                continue;
            };
            if let Some(item) = p.item_for(payload) {
                self.results.push(item);
            }
        }
        if !self.results.is_empty() {
            self.sections.push((0, "Hidden".into()));
        }
    }

    /// List the configured source folders so they can be removed.
    ///
    /// Built here rather than by a plugin: these rows describe apex's own
    /// configuration, and nothing owns them. They are not launchable, so
    /// Enter does nothing and removal lives behind Ctrl+K - deleting a
    /// folder of entries is not something to trigger by pressing Return.
    pub(super) fn fill_sources(&mut self) {
        let sources = crate::config::Config::load().list_values(crate::config::SOURCES);
        let art = self.folder_icon();
        for path in sources {
            let name = std::path::Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(path.as_str())
                .to_string();
            self.results.push(ResultItem {
                plugin: SHELL,
                title: name,
                badge: None,
                category: String::new(),
                subtitle: "Source folder".to_string(),
                payload: path,
                score: 0,
                icon: art.clone(),
            });
        }
        if !self.results.is_empty() {
            self.sections.push((0, "Source folders".into()));
        }
    }

    /// Folder icon for the sources listing, fetched on first use so it costs
    /// nothing for anyone who never opens that view.
    ///
    /// Read from the index file, which the helper stocks with it, rather
    /// than extracted here: extraction loads the imaging DLLs for good.
    /// Falls back to extracting only when there is no index yet.
    pub(super) fn folder_icon(&mut self) -> Option<std::sync::Arc<crate::plugin::Icon>> {
        if self.folder_icon.is_none() {
            self.folder_icon = crate::appindex::load()
                .and_then(|index| index.folder)
                .or_else(|| crate::icon::stock(Stock::Folder).map(std::sync::Arc::new));
        }
        self.folder_icon.clone()
    }

    /// Stop indexing a source folder, and drop the entries it contributed.
    pub(super) fn remove_source(&mut self) {
        let Some(item) = self.results.get(self.selected) else {
            return;
        };
        let target = item.payload.clone();
        let mut sources = crate::config::Config::load().list_values(crate::config::SOURCES);
        sources.retain(|s| !same_path(s, &target));
        crate::config::set_list_file(crate::config::SOURCES, &sources);

        self.mode = Mode::Search;
        // Reindex, or the folder's entries linger until the next reload.
        for p in &mut self.plugins {
            p.refresh();
        }
        let keep = self.selected;
        self.fill_results();
        self.selected = keep.min(self.results.len().saturating_sub(1));
        self.sync_args();
    }

    /// Switch to the hidden-entry listing.
    pub fn show_hidden(&mut self) {
        self.listing = Listing::Hidden;
        self.query.clear();
        self.refresh_results();
    }

    /// Switch to the source-folder listing.
    pub fn show_sources(&mut self) {
        self.listing = Listing::Sources;
        self.query.clear();
        self.refresh_results();
    }

    /// What Enter does to a row, for the bottom bar's hint.
    pub fn enter_hint(&self) -> &'static str {
        if self.listing == Listing::Manage {
            "Toggle"
        } else {
            "Open"
        }
    }

    /// Switch to the sources view: every source and its items.
    pub fn show_manage(&mut self) {
        self.listing = Listing::Manage;
        self.query.clear();
        self.refresh_results();
    }

    /// List every source apex draws from, each as a section of its items,
    /// marking the ones that are turned off. Apex commands and quicklinks
    /// first, then each source folder, then the (long) application list.
    pub(super) fn fill_manage(&mut self) {
        let folders = crate::config::Config::load().list_values(crate::config::SOURCES);
        let mut groups: Vec<(Cow<'static, str>, Vec<ResultItem>)> = Vec::new();
        let first = ["commands", "quicklinks"];
        for id in first {
            if let Some(p) = self.plugins.iter_mut().find(|p| p.id() == id) {
                let mut items = Vec::new();
                p.catalogue(&mut items);
                if !items.is_empty() {
                    groups.push((source_name(id), items));
                }
            }
        }
        for p in &mut self.plugins {
            let id = p.id();
            if id == SEARCH || first.contains(&id) {
                continue;
            }
            let mut items = Vec::new();
            p.catalogue(&mut items);
            if !items.is_empty() {
                groups.push((source_name(id), items));
            }
        }
        // Applications last, with each source folder's entries split out
        // under the folder's own heading.
        if let Some(p) = self.plugins.iter_mut().find(|p| p.id() == SEARCH) {
            let mut items = Vec::new();
            p.catalogue(&mut items);
            let mut per_folder: Vec<(String, Vec<ResultItem>)> =
                folders.iter().map(|f| (f.clone(), Vec::new())).collect();
            let mut apps = Vec::new();
            for item in items {
                match per_folder
                    .iter_mut()
                    .find(|(folder, _)| in_folder(&item.payload, &source_dir(folder)))
                {
                    Some((_, v)) => v.push(item),
                    None => apps.push(item),
                }
            }
            for (folder, v) in per_folder {
                if !v.is_empty() {
                    groups.push((format!("Folder: {}", folder_name(&folder)).into(), v));
                }
            }
            if !apps.is_empty() {
                groups.push((source_name(SEARCH), apps));
            }
        }
        for (title, items) in groups {
            self.sections.push((self.results.len(), title));
            for mut item in items {
                let off = self.hidden.contains(&key(item.plugin, &item.payload));
                item.subtitle = if off { "Off" } else { "On" }.to_string();
                self.dimmed.push(off);
                self.results.push(item);
            }
        }
    }

    /// The rows under the heading that `index` falls in.
    pub(super) fn section_range(&self, index: usize) -> std::ops::Range<usize> {
        let start = self
            .sections
            .iter()
            .rev()
            .find(|(s, _)| *s <= index)
            .map_or(0, |(s, _)| *s);
        let end = self
            .sections
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s > index)
            .min()
            .unwrap_or(self.results.len());
        start..end
    }

    /// The heading that `index` falls under.
    pub(super) fn section_title(&self, index: usize) -> String {
        self.sections
            .iter()
            .rev()
            .find(|(s, _)| *s <= index)
            .map(|(_, t)| t.to_string())
            .unwrap_or_default()
    }

    /// Flip the selected row between on and off.
    pub(super) fn toggle_selected(&mut self) {
        let Some(item) = self.results.get(self.selected) else {
            return;
        };
        let k = key(item.plugin, &item.payload);
        let hide = !self.hidden.contains(&k);
        self.set_keys(vec![k], hide);
    }

    /// Turn every row of the selected row's source on or off.
    pub(super) fn set_source(&mut self, hide: bool) {
        let range = self.section_range(self.selected);
        let keys = self.results[range]
            .iter()
            .map(|i| key(i.plugin, &i.payload))
            .collect();
        self.set_keys(keys, hide);
    }

    /// Hide or restore the selected entry, and persist the change.
    pub(super) fn set_hidden(&mut self, hide: bool) {
        let Some(item) = self.results.get(self.selected) else {
            return;
        };
        let k = key(item.plugin, &item.payload);
        self.set_keys(vec![k], hide);
    }

    /// Hide or restore `keys`, persist, and rebuild the list in place. The
    /// commands that open the Hidden and Sources views can never be hidden:
    /// they are the way back.
    pub(super) fn set_keys(&mut self, keys: Vec<String>, hide: bool) {
        let keys = if hide { protect(keys) } else { keys };
        for k in keys {
            if hide {
                self.hidden.insert(k);
            } else {
                self.hidden.remove(&k);
            }
        }
        let mut values: Vec<String> = self.hidden.iter().cloned().collect();
        values.sort();
        crate::config::set_list_file(HIDDEN, &values);

        self.mode = Mode::Search;
        let keep = self.selected;
        let scroll = self.scroll;
        self.fill_results();
        self.selected = keep.min(self.results.len().saturating_sub(1));
        self.sync_args();
        // In the sources view rows only change state, never position, so
        // stay where the user was instead of jumping back to the top.
        if self.listing == Listing::Manage {
            self.scroll = scroll;
            self.ensure_visible();
        }
    }
}
