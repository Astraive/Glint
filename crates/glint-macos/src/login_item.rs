//! Starting Glint when the user signs in (COR-008), by a launch agent of the
//! user. launchd reads it at the next sign-in; switching Glint off under Login
//! Items is remembered by launchd itself, whatever this file says.

use std::path::{Path, PathBuf};

use glint_platform::{CapabilityError, LoginFile, LoginItem, PlatformSession, login_item_error};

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

fn agent(path: PathBuf) -> Agent {
    Agent(LoginFile {
        path,
        content,
        switched_off: |_| false,
    })
}

struct Agent(LoginFile);

impl LoginItem for Agent {
    fn place(&self) -> String {
        self.0.place()
    }

    fn register(&self, program: &Path) -> Result<bool, CapabilityError> {
        // macOS starts an app that was downloaded and not moved yet from a
        // read-only place with a random name, which is gone afterwards.
        if program.iter().any(|part| part == "AppTranslocation") {
            return Err(login_item_error(
                false,
                "Glint does not start at sign-in yet: move Glint.app to the Applications folder \
                 and start it there",
            ));
        }
        self.0.register(program)
    }

    fn remove(&self) -> Result<bool, CapabilityError> {
        self.0.remove()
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

    #[test]
    fn a_place_that_is_gone_afterwards_is_not_written_down() {
        let path = std::env::temp_dir().join(format!("glint-moved-{}.plist", std::process::id()));
        let program = std::env::temp_dir()
            .join("AppTranslocation/0A1B/d/Glint.app/Contents/MacOS/glint-daemon");
        let error = agent(path.clone()).register(&program).unwrap_err();
        assert!(error.message().contains("Applications"), "{error:?}");
        assert!(!path.exists());
    }

    /// With the system's own checker.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reads_the_agent() {
        let path = std::env::temp_dir().join(format!("glint-agent-{}.plist", std::process::id()));
        let item = agent(path.clone());
        let program = Path::new("/Applications/A & B/glint-daemon");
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
