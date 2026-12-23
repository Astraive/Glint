//! Sign-ins for private Git servers, from the desktop's Secret Service
//! (SRC-007). Read only: Glint never stores one.

/// The user name and password that Git's `libsecret` helper, or a person with
/// `secret-tool store --label=Git protocol https server HOST user NAME`,
/// stored for `host` (`host` or `host:port`). `None` when there is none, when
/// the keyring stays locked, or on another system.
///
/// Asks through libsecret's own `secret-tool`, so without that program there
/// is no sign-in.
pub fn git_credentials(host: &str) -> Option<(String, String)> {
    #[cfg(target_os = "linux")]
    {
        credentials_from("secret-tool".as_ref(), host)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = host;
        None
    }
}

#[cfg(target_os = "linux")]
fn credentials_from(tool: &std::ffi::OsStr, host: &str) -> Option<(String, String)> {
    let (server, port) = host.split_once(':').unwrap_or((host, ""));
    let mut command = std::process::Command::new(tool);
    command.args(["search", "--unlock", "protocol", "https", "server", server]);
    if !port.is_empty() {
        command.args(["port", port]);
    }
    let output = command.stdin(std::process::Stdio::null()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    // The tool prints the attributes on one channel and the secret on the
    // other, and which one is which has changed.
    let mut text = output.stdout;
    text.push(b'\n');
    text.extend(output.stderr);
    let text = String::from_utf8(text).ok()?;
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "))
            .map(str::to_owned)
    };
    // A search without a port also finds the entry of another service on the
    // same computer, whose password is not for this one.
    if port.is_empty() && value("attribute.port").is_some_and(|port| port != "443") {
        return None;
    }
    Some((value("attribute.user")?, value("secret")?))
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn another_system_has_no_sign_in() {
        assert_eq!(super::git_credentials("nobody.invalid"), None);
    }

    /// A stand-in for `secret-tool`: a runner has no desktop keyring.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_secret_tool_prints_is_read() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        use super::{credentials_from, git_credentials};

        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("secret-tool");
        let script = "#!/bin/sh\n\
            case \"$*\" in 'search --unlock protocol https server git.example'*) ;; *) exit 0;; esac\n\
            echo '[/org/freedesktop/secrets/collection/login/1]'\n\
            echo 'label = Git: https://git.example:8443/'\n\
            echo 'secret = hunter 2'\n\
            echo 'schema = org.git.Password' >&2\n\
            echo 'attribute.port = 8443' >&2\n\
            echo 'attribute.user = me' >&2\n";
        fs::write(&tool, script).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        let find = |host| credentials_from(tool.as_os_str(), host);
        assert_eq!(
            find("git.example:8443"),
            Some(("me".to_owned(), "hunter 2".to_owned()))
        );
        // The entry is for port 8443 only.
        assert_eq!(find("git.example"), None);
        assert_eq!(find("other.example"), None);
        assert_eq!(credentials_from("/none/secret-tool".as_ref(), "a"), None);
        assert_eq!(git_credentials("nobody.invalid"), None);
    }
}
