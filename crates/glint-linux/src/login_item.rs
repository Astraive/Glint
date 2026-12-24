//! Starting Glint when the user signs in (COR-008), by the desktop entry that
//! the XDG autostart specification describes. GNOME, Plasma and Xfce read it;
//! Hyprland, Sway and Niri do so only with a tool such as `dex` or systemd's
//! `xdg-desktop-autostart.target`.

use std::path::PathBuf;

use glint_platform::{LoginFile, LoginItem, PlatformSession};

/// The login item of a Linux session. `None` for another system's, or when the
/// user has no home directory.
pub fn login_item(session: &PlatformSession) -> Option<Box<dyn LoginItem>> {
    if session.os() != "linux" {
        return None;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".config")))?;
    Some(Box::new(entry(config.join("autostart/glint.desktop"))))
}

fn entry(path: PathBuf) -> LoginFile {
    LoginFile {
        path,
        content,
        switched_off,
    }
}

fn content(program: &str) -> String {
    // Quoted for the command line, then escaped as the value of a key.
    let mut quoted = String::new();
    for character in program.chars() {
        match character {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', character]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    let exec = quoted.replace('\\', "\\\\");
    // Without the program there is nothing to start: Glint was removed.
    let try_exec = program.replace('\\', "\\\\");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Glint\n\
         Comment=Themes for your desktop\n\
         Exec=\"{exec}\"\n\
         TryExec={try_exec}\n\
         Terminal=false\n\
         NoDisplay=true\n"
    )
}

/// How desktops note that the user switched an entry off.
fn switched_off(content: &str) -> bool {
    content.lines().any(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            matches!(
                (key.trim(), value.trim()),
                ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false")
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_survives_the_quoting() {
        assert!(content("/usr/bin/glint-daemon").contains("\nExec=\"/usr/bin/glint-daemon\"\n"));
        // The examples of the specification: `\$` for the shell-like quoting,
        // whose backslash is doubled again in the file.
        assert!(
            content("/opt/a \"b\" $c 5%/x")
                .contains("\nExec=\"/opt/a \\\\\"b\\\\\" \\\\$c 5%%/x\"\n")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_entry_comes_changes_and_goes() {
        use std::path::Path;

        let home = tempfile::tempdir().unwrap();
        let item = entry(home.path().join("autostart/glint.desktop"));
        assert!(!item.remove().unwrap(), "there was none");
        let (old, new) = (Path::new("/opt/old/glint-daemon"), Path::new("/opt/new"));
        assert!(item.register(old).unwrap());
        assert!(!item.register(old).unwrap(), "nothing changed");
        assert!(item.register(new).unwrap(), "the program moved");
        let text = std::fs::read_to_string(&item.path).unwrap();
        assert!(text.contains("Exec=\"/opt/new\""), "{text}");
        assert_eq!(
            std::fs::read_dir(home.path().join("autostart"))
                .unwrap()
                .count(),
            1,
            "only the entry"
        );

        // Switched off in the desktop's settings: it stays so.
        let off = format!("{text}Hidden=true\n");
        std::fs::write(&item.path, &off).unwrap();
        assert!(!item.register(old).unwrap());
        assert_eq!(std::fs::read_to_string(&item.path).unwrap(), off);

        assert!(item.remove().unwrap());
        assert!(!item.path.exists());
    }

    #[test]
    fn a_path_that_no_entry_can_hold_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let item = entry(home.path().join("glint.desktop"));
        let two_lines = home.path().join("a\nExec=other");
        for program in [std::path::Path::new("glint-daemon"), &two_lines] {
            item.register(program).unwrap_err();
        }
        assert!(!item.path.exists());
    }
}
