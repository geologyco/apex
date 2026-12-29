//! Starting with the Mac, as `[general] start_on_startup` says.

use std::path::PathBuf;

use crate::config::{self, Config};

/// The name apex goes by with launchd, which starts what is to run at login.
const LABEL: &str = "computer.shiva.apex";

/// Make the file that has launchd start apex match the config. It is read at
/// the next login: the apex that writes it is running already.
pub fn ensure(config: &Config) {
    let Some(path) = agent_file() else { return };
    if !config.start_on_startup() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    let Ok(exe) = own_path() else { return };
    let new = agent(&exe);
    if std::fs::read_to_string(&path).ok().as_ref() != Some(&new)
        && let Err(e) = config::write_file(&path, new.as_bytes())
    {
        crate::dlog!("setup: could not write {}: {e}", path.display());
    }
}

/// What launchd reads. Without the last key it would hold back a program with
/// no window of the usual kind.
fn agent(exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
		<string>daemon</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
</dict>
</plist>
"#
    )
}

/// Where apex is installed.
pub fn own_path() -> std::io::Result<String> {
    Ok(std::env::current_exe()?.to_string_lossy().into_owned())
}

fn agent_file() -> Option<PathBuf> {
    // The tests leave what starts with this Mac alone.
    let dir = if cfg!(test) {
        config::state_dir()?
    } else {
        config::expand_home("~/Library/LaunchAgents").into()
    };
    Some(dir.join(format!("{LABEL}.plist")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apex_starts_at_login_only_while_the_config_says_so() {
        let path = agent_file().unwrap();
        ensure(&Config::from_text("[general]\nstart_on_startup = true\n"));
        let lint = std::process::Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&path)
            .status();
        assert!(lint.unwrap().success());
        ensure(&Config::from_text(""));
        assert!(!path.exists());
    }

    #[test]
    fn a_path_may_have_any_letter_in_it() {
        assert!(agent("/a & <b>/apex").contains("<string>/a &amp; &lt;b>/apex</string>"));
    }
}
