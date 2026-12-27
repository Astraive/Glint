//! Starting Glint when the user signs in (COR-008), by a launch agent of the
//! user. launchd reads it at the next sign-in; switching Glint off under Login
//! Items is remembered by launchd itself, whatever this file says.

use std::path::PathBuf;

use glint_platform::{LoginFile, LoginItem, PlatformSession};

const LABEL: &str = "com.astraive.glint";

/// The login item of a macOS session. `None` for another system's, or when the
/// user has no home directory.
pub fn login_item(session: &PlatformSession) -> Option<Box<dyn LoginItem>> {
    if session.os() != "macos" {
        return None;
    }
    let agents = std::env::home_dir()?.join("Library/LaunchAgents");
    Some(Box::new(agent(agents.join(format!("{LABEL}.plist")))))
}

fn agent(path: PathBuf) -> LoginFile {
    LoginFile {
        path,
        content,
        switched_off: |_| false,
    }
}

fn content(program: &str) -> String {
    let program = program
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>ProcessType</key>
	<string>Interactive</string>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_stays_text() {
        let text = content("/Applications/A & B <1>/glint-daemon");
        assert!(text.contains("<string>/Applications/A &amp; B &lt;1&gt;/glint-daemon</string>"));
    }

    /// With the system's own checker.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reads_the_agent() {
        let path = std::env::temp_dir().join(format!("glint-agent-{}.plist", std::process::id()));
        let item = agent(path.clone());
        let program = std::path::Path::new("/Applications/A & B/glint-daemon");
        assert!(item.register(program).unwrap());
        assert!(!item.register(program).unwrap(), "nothing changed");
        let output = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.0", "raw", "-o", "-"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(item.remove().unwrap());
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            "/Applications/A & B/glint-daemon"
        );
        assert!(!path.exists());
    }
}
