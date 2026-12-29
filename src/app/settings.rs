//! The settings view: what the config says of apex itself, each row a setting
//! that Enter moves on to its next value. That is written to the file and
//! taken up at once, so there is nothing to save.

use super::*;
use crate::config;
use crate::fuzzy::{Query, Target};
use crate::plugin::Icon;

/// The values a setting goes round, as the config has them and as they are
/// shown. The first is what holds when the config says nothing.
type Values = &'static [(&'static str, &'static str)];

const ON: Values = &[("true", "On"), ("false", "Off")];
const OFF: Values = &[("false", "Off"), ("true", "On")];

struct Setting {
    section: &'static str,
    key: &'static str,
    title: Cow<'static, str>,
    values: Values,
}

/// Every setting, by its heading.
fn settings() -> [(&'static str, Vec<Setting>); 3] {
    let setting = |section, key, title: &'static str, values| Setting {
        section,
        key,
        title: title.into(),
        values,
    };
    let look = |key, title, values| setting("appearance", key, title, values);
    let on_at_login = if cfg!(windows) { ON } else { OFF };
    let mut general = vec![setting(
        "general",
        "start_on_startup",
        "Start at Login",
        on_at_login,
    )];
    if let Some(name) = crate::platform::TRAY {
        general.push(setting("general", "tray_icon", name, ON));
    }
    general.push(setting("general", "website_icons", "Website Icons", ON));
    let plugins = crate::plugins::ALL
        .into_iter()
        // Without them there would be no way back here.
        .filter(|(id, _)| *id != crate::plugins::commands::ID)
        .map(|(id, _)| Setting {
            section: "plugins",
            key: id,
            title: source_name(id),
            values: if Config::from_text("").plugin_enabled(id) {
                ON
            } else {
                OFF
            },
        })
        .collect();
    [
        (
            "Appearance",
            vec![
                look(
                    "theme",
                    "Theme",
                    &[
                        ("system", "Same as System"),
                        ("dark", "Dark"),
                        ("light", "Light"),
                    ],
                ),
                look(
                    "backdrop",
                    "Background",
                    &[("acrylic", "Blurred"), ("none", "Solid")],
                ),
                look(
                    "opacity",
                    "Tint over the Blur",
                    &[
                        ("0.5", "Medium"),
                        ("0.7", "Strong"),
                        ("0.9", "Nearly Solid"),
                        ("0.3", "Faint"),
                    ],
                ),
                look("animation", "Fade In", OFF),
            ],
        ),
        ("General", general),
        ("Plugins", plugins),
    ]
}

impl Setting {
    /// Which of its values it has. `None` when it is one of the user's own.
    fn at(&self, config: &Config) -> Option<usize> {
        let Some(now) = config.string(self.section, self.key) else {
            return Some(0);
        };
        let is = |(value, _): &(&str, &str)| value.eq_ignore_ascii_case(now);
        self.values.iter().position(is)
    }

    fn shown(&self, config: &Config) -> String {
        let own = || config.string(self.section, self.key).unwrap_or_default();
        self.at(config)
            .map_or_else(own, |i| self.values[i].1)
            .into()
    }

    /// The value after the one it has, as it is written to the config.
    fn next(&self, config: &Config) -> String {
        let next = self.at(config).map_or(0, |i| (i + 1) % self.values.len());
        let value = self.values[next].0;
        let bare = value.parse::<f32>().is_ok() || matches!(value, "true" | "false");
        if bare {
            value.to_string()
        } else {
            format!("\"{value}\"")
        }
    }
}

impl App {
    /// List the settings that match the query.
    pub(super) fn fill_settings(&mut self) {
        let config = Config::load();
        let query = Query::new(self.query.text());
        let icon = Arc::new(Icon::glyph(Stock::Settings));
        for (heading, settings) in settings() {
            let first = self.results.len();
            for s in settings {
                if query.filter(&Target::new(&s.title)).is_some() {
                    self.results.push(ResultItem {
                        plugin: SHELL,
                        subtitle: s.shown(&config).into(),
                        payload: format!("{}.{}", s.section, s.key).into(),
                        title: s.title.into(),
                        badge: None,
                        category: "".into(),
                        score: 0,
                        icon: Some(icon.clone()),
                    });
                }
            }
            if self.results.len() > first {
                self.sections.push((first, heading.into()));
            }
        }
    }

    /// Move the selected setting on to its next value.
    pub(super) fn change_setting(&mut self) -> UiOutcome {
        let Some(item) = self.results.get(self.selected) else {
            return UiOutcome::Stay;
        };
        let mut all = settings().into_iter().flat_map(|(_, settings)| settings);
        let Some(s) = all.find(|s| *item.payload == format!("{}.{}", s.section, s.key)) else {
            return UiOutcome::Stay;
        };
        config::set_value_file(s.section, s.key, &s.next(&Config::load()));
        let config = Config::load();
        match s.section {
            "appearance" => self.read_appearance(&config),
            "plugins" => self.read_plugins(&config),
            _ if s.key == "website_icons" => {
                let links = crate::plugins::quicklinks::ID;
                if let Some(p) = self.plugins.iter_mut().find(|p| p.id() == links) {
                    p.refresh();
                }
            }
            _ => crate::setup::ensure(&config),
        }
        self.requery();
        // The rest is the window's to take up.
        UiOutcome::Shell(ShellCommand::Settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_goes_round_its_values_and_back_from_one_of_the_users_own() {
        let all: Vec<Setting> = settings().into_iter().flat_map(|(_, s)| s).collect();
        let find = |key: &str| all.iter().find(|s| s.key == key).unwrap();
        let theme = find("theme");
        let mut config = Config::from_text("");
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(theme.shown(&config));
            let next = theme.next(&config);
            config = Config::from_text(&format!("[appearance]\ntheme = {next}\n"));
        }
        assert_eq!(seen, ["Same as System", "Dark", "Light", "Same as System"]);

        let config = Config::from_text("[appearance]\nopacity = 0.42\n[plugins]\nsearch = false\n");
        assert_eq!(find("opacity").shown(&config), "0.42");
        assert_eq!(find("opacity").next(&config), "0.5");
        assert_eq!(find("search").shown(&config), "Off");
        assert_eq!(find("search").next(&config), "true");
        // Off unless asked for: it keeps what other programs copy.
        assert_eq!(find("clipboard").shown(&config), "Off");
    }
}
