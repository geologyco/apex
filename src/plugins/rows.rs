//! Rows that are always there: the commands of apex and of the system, and
//! the ones that open a view.

use std::sync::Arc;

use crate::fuzzy::{Query, Target};
use crate::plugin::{Aliases, Icon, ResultItem};

use super::placed;

/// How much a keyword-only hit is docked, so a row whose *label* matches
/// always outranks one that only matched a hidden synonym.
const KEYWORD_PENALTY: i32 = 12;

pub struct Row {
    /// The payload. An alias points at it, so it has to differ from those of
    /// every other plugin that takes aliases.
    pub id: &'static str,
    title: Arc<str>,
    matched: Target,
    /// Label plus hidden synonyms, matched separately so that scoring the
    /// label is unaffected by however many keywords a row carries.
    synonyms: Target,
    icon: Option<Arc<Icon>>,
}

impl Row {
    /// `keywords` are what people may type instead of what the label says.
    pub fn new(
        id: &'static str,
        label: &'static str,
        keywords: &str,
        icon: Option<Arc<Icon>>,
    ) -> Self {
        Self {
            id,
            title: label.strip_prefix("Apex: ").unwrap_or(label).into(),
            matched: Target::new(label),
            synonyms: Target::new(&format!("{label} {keywords}")),
            icon,
        }
    }
}

/// The rows of one plugin.
pub struct Rows {
    pub plugin: &'static str,
    /// Shown dimmed after each title, as Raycast shows the extension a
    /// command is from.
    pub category: &'static str,
    pub rows: Vec<Row>,
    pub aliases: Aliases,
}

impl Rows {
    fn item(&self, row: &Row, alias: Option<Arc<str>>, score: i32) -> ResultItem {
        ResultItem {
            plugin: self.plugin,
            title: row.title.clone(),
            badge: alias,
            category: self.category.into(),
            subtitle: "Command".into(),
            payload: row.id.into(),
            score,
            icon: row.icon.clone(),
        }
    }

    pub fn query(&self, q: &Query, out: &mut Vec<ResultItem>) {
        let ranker = self.aliases.ranker(q);
        for row in &self.rows {
            let synonym = row.synonyms.score(q).map(|s| s - KEYWORD_PENALTY);
            let (score, alias) = match ranker.rank(&row.matched, row.id) {
                // `None` is less than any score.
                Some((score, alias)) => (Some(score).max(synonym), alias),
                None => (synonym, self.aliases.of(row.id)),
            };
            if let Some(score) = score {
                out.push(self.item(row, alias, score));
            }
        }
    }

    pub fn item_for(&self, id: &str) -> Option<ResultItem> {
        let row = self.rows.iter().find(|row| row.id == id)?;
        Some(self.item(row, self.aliases.of(id), 0))
    }

    pub fn browse(&self, limit: usize, out: &mut Vec<ResultItem>) {
        let placed = placed(out, self.plugin);
        let rows = self.rows.iter();
        out.extend(
            rows.filter(|row| !placed.iter().any(|p| **p == *row.id))
                .take(limit)
                .map(|row| self.item(row, self.aliases.of(row.id), 0)),
        );
    }
}
