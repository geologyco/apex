//! Writing the config back. The file is the user's, often symlinked into
//! dotfiles, so writes are line surgery on what apex owns; everything else,
//! comments included, is preserved byte-for-byte.

use super::*;

/// Insert or replace an alias line. Removes any previous line with the same
/// alias or the same app id (one alias per app).
pub(super) fn upsert_alias_text(text: &str, alias: &str, app_id: &str) -> String {
    // Targets compare case-insensitively: a hand-written quicklink alias may
    // carry the section header's original casing, and app ids are Windows
    // paths / AppUserModelIDs.
    let mut lines = drop_alias_lines(text, |k, v| k == alias || v.eq_ignore_ascii_case(app_id));
    let new_line = format!("{alias} = \"{app_id}\"");
    match alias_section_end(&lines) {
        Some(idx) => lines.insert(idx, new_line),
        None => {
            if !lines.last().is_none_or(|l| l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[aliases]".to_string());
            lines.push(new_line);
        }
    }
    join_lines(lines)
}

/// Remove every alias pointing at `app_id`.
pub(super) fn remove_alias_text(text: &str, app_id: &str) -> String {
    join_lines(drop_alias_lines(text, |_, v| {
        v.eq_ignore_ascii_case(app_id)
    }))
}

/// Lines of `text` minus `[aliases]` entries matching `drop(key, value)`.
pub(super) fn drop_alias_lines(text: &str, drop: impl Fn(&str, &str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_aliases = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_aliases = name.trim().eq_ignore_ascii_case("aliases");
        } else if in_aliases {
            if let Some((k, v)) = trimmed.split_once('=') {
                if drop(&k.trim().to_lowercase(), unquote(v.trim())) {
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    out
}

/// Index just past the last non-blank line of `[section]`, if present.
pub(super) fn section_end(lines: &[String], section: &str) -> Option<usize> {
    let mut inside = false;
    let mut end = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = header_name(line) {
            if inside {
                break;
            }
            inside = name.eq_ignore_ascii_case(section);
            if inside {
                end = Some(i + 1);
            }
        } else if inside && !line.trim().is_empty() {
            end = Some(i + 1);
        }
    }
    end
}

pub(super) fn alias_section_end(lines: &[String]) -> Option<usize> {
    section_end(lines, "aliases")
}

/// Insert or replace a single `key = value` line inside `[section]`.
///
/// Line surgery, like the alias and quicklink writers: every other line,
/// comments included, is preserved byte-for-byte. A trailing comment on the
/// replaced line is carried over rather than silently dropped.
pub(super) fn upsert_key_text(text: &str, section: &str, key: &str, value: &str) -> String {
    let new_line = format!("{key} = {value}");
    let mut lines: Vec<String> = Vec::new();
    let mut inside = false;
    let mut replaced = false;

    for line in text.lines() {
        if let Some(name) = header_name(line) {
            inside = name.eq_ignore_ascii_case(section);
        } else if inside
            && !replaced
            && strip_comment(line)
                .split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        {
            let comment = line[strip_comment(line).len()..].trim();
            lines.push(if comment.is_empty() {
                new_line.clone()
            } else {
                format!("{new_line}  {comment}")
            });
            replaced = true;
            continue;
        }
        lines.push(line.to_string());
    }

    if !replaced {
        match section_end(&lines, section) {
            Some(idx) => lines.insert(idx, new_line),
            None => {
                if !lines.last().is_none_or(|l| l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.push(format!("[{section}]"));
                lines.push(new_line);
            }
        }
    }
    join_lines(lines)
}

/// Persist a `[general]` boolean.
pub fn set_general_flag_file(key: &str, value: bool) {
    let v = if value { "true" } else { "false" };
    edit_config_file(|text| upsert_key_text(text, "general", key, v));
}

pub(super) fn join_lines(lines: Vec<String>) -> String {
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

/// The section name of a `[header]` line, if this line is one.
pub(super) fn header_name(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .map(str::trim)
}

/// Lines of `text` with the whole `[section]` block removed.
pub(super) fn drop_section_lines(text: &str, section: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_target = false;
    for line in text.lines() {
        if let Some(name) = header_name(line) {
            in_target = name.eq_ignore_ascii_case(section);
        }
        if !in_target {
            out.push(line.to_string());
        }
    }
    out
}

pub(super) fn trim_trailing_blanks(lines: &mut Vec<String>) {
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
}

/// Replace a `[section]` block, or append it if absent. Appending at the end
/// is always safe: a table header closes whatever section preceded it.
pub(super) fn upsert_section_text(text: &str, section: &str, entries: &[(&str, &str)]) -> String {
    let mut lines = drop_section_lines(text, section);
    trim_trailing_blanks(&mut lines);
    lines.push(String::new());
    lines.push(format!("[{section}]"));
    for (key, value) in entries {
        if !value.is_empty() {
            lines.push(format!("{key} = {}", quote(value)));
        }
    }
    join_lines(lines)
}

pub(super) fn remove_section_text(text: &str, section: &str) -> String {
    let mut lines = drop_section_lines(text, section);
    trim_trailing_blanks(&mut lines);
    join_lines(lines)
}

/// Rewrite a numbered-key section from scratch, renumbering from 1.
///
/// Whole-section replacement rather than per-line surgery: the keys are
/// positional, so removing one entry would otherwise leave a gap.
pub fn set_list_file(section: &str, values: &[String]) {
    let keys: Vec<(String, String)> = values
        .iter()
        .enumerate()
        .map(|(i, v)| ((i + 1).to_string(), v.clone()))
        .collect();
    let entries: Vec<(&str, &str)> = keys.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    edit_config_file(|text| upsert_section_text(text, section, &entries));
}

pub fn upsert_quicklink_file(slug: &str, entries: &[(&str, &str)]) {
    let section = format!("quicklinks.{slug}");
    edit_config_file(|text| upsert_section_text(text, &section, entries));
}

pub fn remove_quicklink_file(slug: &str) {
    let section = format!("quicklinks.{slug}");
    edit_config_file(|text| remove_section_text(text, &section));
}

pub(super) fn edit_config_file(edit: impl Fn(&str) -> String) {
    let Some(path) = config_path() else { return };
    let Some(text) = read_config(&path) else {
        return;
    };
    if let Err(e) = write_file(&path, edit(&text).as_bytes()) {
        crate::dlog!("config: could not write {}: {e}", path.display());
    }
}

/// The config as it is on disk, or the default one while there is none.
/// `None` when there is one that cannot be read, which must then never be
/// written over.
pub(super) fn read_config(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(DEFAULT_CONFIG.to_string()),
        Err(e) => {
            crate::dlog!("config: could not read {}: {e}", path.display());
            None
        }
    }
}

/// Write a whole file in one step, so nothing ever reads half of one and a
/// crash or a full disk leaves the old one as it was. A symlink is written
/// through, not over: the config often is one, into a dotfiles repo.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let Ok(target) = std::fs::canonicalize(path) else {
        // Nothing there yet to lose.
        return std::fs::write(path, bytes);
    };
    let tmp = target.with_extension(format!("{}.tmp", std::process::id()));
    let written = std::fs::write(&tmp, bytes).and_then(|()| {
        std::fs::set_permissions(&tmp, std::fs::metadata(&target)?.permissions())?;
        // Windows refuses while some other program has the old file open.
        std::fs::rename(&tmp, &target).or_else(|_| std::fs::write(&target, bytes))
    });
    // Gone already, unless one of those failed.
    let _ = std::fs::remove_file(&tmp);
    written
}

pub fn upsert_alias_file(alias: &str, app_id: &str) {
    edit_config_file(|text| upsert_alias_text(text, alias, app_id));
}

pub fn remove_alias_file(app_id: &str) {
    edit_config_file(|text| remove_alias_text(text, app_id));
}

/// Reduce free text to a bare TOML key: lowercase, spaces to `-`, keep only
/// `a-z 0-9 - _ .`. Used for both alias names and quicklink slugs, which are
/// written as bare keys and section names respectively.
pub fn sanitize_key(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'a'..='z' | '0'..='9' | '-' | '_' | '.' => Some(c),
            ' ' => Some('-'),
            _ => None,
        })
        .collect()
}

/// Strip characters that the writer cannot represent. [`quote`] falls back to
/// a basic string when a value contains `'`, so a value containing both quote
/// styles would be unrepresentable. Double quotes are kept otherwise - a
/// quicklink's `{argument name="query"}` needs them - and lose only to an
/// apostrophe in the same value, the commoner of the two in names.
pub fn sanitize_value(text: &str) -> String {
    let both = text.contains('\'') && text.contains('"');
    text.trim()
        .chars()
        .filter(|c| !(both && *c == '"') && !c.is_control())
        .collect()
}

/// Quote a value for writing back to the file.
///
/// Prefers TOML *literal* strings (single quotes), which process no escape
/// sequences - exactly matching this parser, and the only form in which a
/// Windows path like `C:\Users\me` is both valid TOML and round-trips
/// unchanged. Falls back to a basic string when the value contains a single
/// quote; callers strip double quotes beforehand so the two can never clash.
pub(super) fn quote(v: &str) -> String {
    if v.contains('\'') {
        format!("\"{v}\"")
    } else {
        format!("'{v}'")
    }
}
