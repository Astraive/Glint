//! Sign-ins for private Git servers, from the macOS keychain (SRC-007). Read
//! only: Glint never stores one.

/// The user name and password that Git, or a person with
/// `security add-internet-password -r htps -s HOST -a NAME -w`, stored for
/// `host` (`host` or `host:port`). `None` when there is none, when the user
/// refuses, or on another system.
///
/// Asks through the system's own `security` tool, which shows the keychain's
/// permission prompt when the entry needs one.
pub fn git_credentials(host: &str) -> Option<(String, String)> {
    #[cfg(target_os = "macos")]
    {
        let ask = |secret_only: bool| {
            let (server, port) = host.split_once(':').unwrap_or((host, ""));
            let mut command = std::process::Command::new("/usr/bin/security");
            command.args(["find-internet-password", "-r", "htps", "-s", server]);
            if !port.is_empty() {
                command.args(["-P", port]);
            }
            if secret_only {
                command.arg("-w");
            }
            let output = command.output().ok()?;
            let text = String::from_utf8(output.stdout).ok()?;
            output.status.success().then_some(text)
        };
        let entry = ask(false)?;
        // A search without a port also finds the entry of another service on
        // the same computer, whose password is not for this one.
        if !host.contains(':') && !matches!(port(&entry), 0 | 443) {
            return None;
        }
        let name = account(&entry)?;
        let secret = ask(true)?;
        Some((name, secret.trim_end_matches('\n').to_owned()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = host;
        None
    }
}

/// The account in what `security` prints: `    "acct"<blob>="me"`.
#[cfg(any(target_os = "macos", test))]
fn account(text: &str) -> Option<String> {
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("\"acct\"<blob>="))?;
    let name = line.strip_prefix('"')?.strip_suffix('"')?;
    Some(name.to_owned())
}

/// The port in what `security` prints, `    "port"<uint32>=0x000020FB`; 0 for
/// an entry without one.
#[cfg(any(target_os = "macos", test))]
fn port(text: &str) -> u32 {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("\"port\"<uint32>=0x"))
        .and_then(|digits| u32::from_str_radix(digits.get(..8)?, 16).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{account, git_credentials, port};

    #[test]
    fn the_account_is_found_in_the_entry() {
        let text = "keychain: \"/Users/me/Library/Keychains/login.keychain-db\"\n\
                    class: \"inet\"\nattributes:\n    0x00000007 <blob>=\"host\"\n    \
                    \"acct\"<blob>=\"me\"\n    \"port\"<uint32>=0x00000000 \n";
        assert_eq!(account(text).as_deref(), Some("me"));
        assert_eq!(port(text), 0);
        assert_eq!(port("    \"port\"<uint32>=0x000020FB \n"), 8443);
        assert_eq!(account("    \"acct\"<blob>=<NULL>\n"), None);
        assert_eq!(account(""), None);
    }

    #[test]
    fn a_host_without_a_sign_in_has_none() {
        assert_eq!(git_credentials("nobody.invalid"), None);
    }

    /// A real entry of the keychain, made and removed with the system's own
    /// tool.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_entry_of_the_keychain_is_read() {
        let host = format!("glint-test-{}.invalid", std::process::id());
        let security = |arguments: &[&str]| {
            let output = std::process::Command::new("/usr/bin/security")
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        let entry = ["-r", "htps", "-s", &host, "-a", "me"];
        let add = ["add-internet-password", "-w", "hunter2"];
        security(&[&add[..], &entry].concat());
        let found = git_credentials(&host);
        security(&[&["delete-internet-password"][..], &entry].concat());
        let me = Some(("me".to_owned(), "hunter2".to_owned()));
        assert_eq!(found, me);
        assert_eq!(git_credentials(&host), None);

        // An entry for one port is not for another.
        let entry = [&entry[..], &["-P", "8443"]].concat();
        security(&[&add[..], &entry].concat());
        let found = [host.clone(), format!("{host}:8443")].map(|host| git_credentials(&host));
        security(&[&["delete-internet-password"][..], &entry].concat());
        assert_eq!(found, [None, me]);
    }
}
