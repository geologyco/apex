//! Built-in plugins. Each is only constructed when enabled.

pub mod commands;
pub mod quicklinks;
pub mod scripts;
pub mod search;
mod template;

use std::sync::Arc;

use crate::plugin::ResultItem;

/// The payloads `plugin` has in `rows` already, for [`browse`] to skip.
///
/// [`browse`]: crate::plugin::Plugin::browse
fn placed(rows: &[ResultItem], plugin: &str) -> Vec<Arc<str>> {
    rows.iter()
        .filter(|row| row.plugin == plugin)
        .map(|row| row.payload.clone())
        .collect()
}
