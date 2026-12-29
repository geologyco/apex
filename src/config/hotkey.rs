//! The `[hotkey]` section, as Windows numbers it: `MOD_*` flags and a virtual
//! key code. macOS translates them.

use std::collections::HashMap;

pub fn hotkey_from(values: &HashMap<(String, String), String>) -> Option<(u32, u32)> {
    let mods = values.get(&("hotkey".to_string(), "modifiers".to_string()))?;
    let key = values.get(&("hotkey".to_string(), "key".to_string()))?;
    Some((parse_mods(mods)?, parse_key(key)?))
}

fn parse_mods(s: &str) -> Option<u32> {
    let s = s.trim().to_lowercase();
    if s == "none" {
        return Some(0);
    }
    let mut mods = 0u32;
    for part in s.split('+') {
        mods |= match part.trim() {
            "alt" | "option" | "opt" => 0x1,
            "ctrl" | "control" => 0x2,
            "shift" => 0x4,
            "win" | "super" | "cmd" | "command" => 0x8,
            _ => return None,
        };
    }
    Some(mods)
}

fn parse_key(s: &str) -> Option<u32> {
    let s = s.trim().to_lowercase();
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c @ 'a'..='z'), None) => return Some(0x41 + (c as u32 - 'a' as u32)),
        (Some(c @ '0'..='9'), None) => return Some(0x30 + (c as u32 - '0' as u32)),
        _ => {}
    }
    if let Some(n) = s.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    match s.as_str() {
        "space" => Some(0x20),
        "escape" | "esc" => Some(0x1B),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "grave" | "backtick" | "`" => Some(0xC0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names() {
        assert_eq!(parse_key("a"), Some(0x41));
        assert_eq!(parse_key("Z"), Some(0x5A));
        assert_eq!(parse_key("7"), Some(0x37));
        assert_eq!(parse_key("f1"), Some(0x70));
        assert_eq!(parse_key("f24"), Some(0x87));
        assert_eq!(parse_key("f25"), None);
        assert_eq!(parse_key("space"), Some(0x20));
        assert_eq!(parse_key("nope"), None);
    }

    #[test]
    fn modifier_combos() {
        assert_eq!(parse_mods("ctrl"), Some(0x2));
        assert_eq!(parse_mods("Ctrl+Shift"), Some(0x6));
        assert_eq!(parse_mods("win+alt"), Some(0x9));
        assert_eq!(parse_mods("Cmd + Option"), Some(0x9));
        assert_eq!(parse_mods("none"), Some(0));
        assert_eq!(parse_mods("hyper"), None);
    }
}
