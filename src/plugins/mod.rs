//! Built-in plugins. Each is only constructed when enabled.

pub mod calculator;
pub mod clipboard;
pub mod commands;
pub mod quicklinks;
mod rows;
pub mod scripts;
pub mod search;
pub mod system;
mod template;
pub mod windows;

use std::sync::Arc;

use crate::config::Config;
use crate::plugin::{Aliases, Plugin, ResultItem};

type Build = fn(&Config, &Aliases) -> Box<dyn Plugin>;

/// Every plugin there is: its id, which is also its key in `[plugins]`, and
/// what makes it. Their rows come in this order in the default list.
pub const ALL: [(&str, Build); 8] = [
    (search::ID, |_, aliases| {
        Box::new(search::Search::new(aliases.clone()))
    }),
    (quicklinks::ID, |config, aliases| {
        let links = config.subtables(quicklinks::ID);
        Box::new(quicklinks::Quicklinks::new(links, aliases.clone()))
    }),
    (scripts::ID, |config, aliases| {
        let folders = config.script_folders();
        Box::new(scripts::Scripts::new(folders, aliases.clone()))
    }),
    (windows::ID, |_, aliases| {
        Box::new(windows::Windows::new(aliases.clone()))
    }),
    (clipboard::ID, |_, aliases| {
        Box::new(clipboard::Clipboard::new(aliases.clone()))
    }),
    (system::ID, |_, aliases| {
        Box::new(system::System::new(aliases.clone()))
    }),
    (calculator::ID, |_, _| {
        Box::<calculator::Calculator>::default()
    }),
    (commands::ID, |_, _| Box::<commands::Commands>::default()),
];

/// The payloads `plugin` has in `rows` already, for [`browse`] to skip.
///
/// [`browse`]: crate::plugin::Plugin::browse
fn placed(rows: &[ResultItem], plugin: &str) -> Vec<Arc<str>> {
    rows.iter()
        .filter(|row| row.plugin == plugin)
        .map(|row| row.payload.clone())
        .collect()
}
