//! Sign-ins for private Git servers, from the Windows Credential Manager
//! (SRC-007). Read only: Glint never stores one.

/// The user name and password that Git Credential Manager, or a person with
/// `cmdkey /generic:git:https://HOST /user:NAME /pass`, stored for `host`
/// (`host` or `host:port`). `None` when there is none, or on another system.
pub fn git_credentials(host: &str) -> Option<(String, String)> {
    #[cfg(windows)]
    {
        read(&format!("git:https://{host}"))
    }
    #[cfg(not(windows))]
    {
        let _ = host;
        None
    }
}

#[cfg(windows)]
fn read(target: &str) -> Option<(String, String)> {
    use windows::Win32::Security::Credentials::{
        CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
    };
    use windows::core::HSTRING;

    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `target` is a NUL-terminated string and `found` a valid place
    // for the pointer that the call returns on success.
    unsafe {
        CredReadW(
            &HSTRING::from(target),
            CRED_TYPE_GENERIC,
            None,
            &raw mut found,
        )
    }
    .ok()?;
    // SAFETY: the call succeeded, so `found` points to a credential whose
    // name is NUL-terminated and whose blob has the size it says. Both are
    // copied before `CredFree`.
    unsafe {
        let credential = &*found;
        let name = (!credential.UserName.is_null())
            .then(|| credential.UserName.to_string().ok())
            .flatten();
        let secret = (!credential.CredentialBlob.is_null()).then(|| {
            std::slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
            .to_vec()
        });
        CredFree(found.cast());
        Some((name?, password(&secret?)?))
    }
}

/// Git Credential Manager and `cmdkey` store UTF-16.
#[cfg(any(windows, test))]
fn password(blob: &[u8]) -> Option<String> {
    let units = blob.chunks_exact(2);
    if !units.remainder().is_empty() {
        return None;
    }
    let units: Vec<u16> = units
        .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

#[cfg(test)]
mod tests {
    use super::{git_credentials, password};

    #[test]
    fn a_password_is_utf_16() {
        assert_eq!(password(b"p\0\xe4\0").as_deref(), Some("p\u{e4}"));
        assert_eq!(password(b"odd"), None);
        assert_eq!(password(b"\0\xd8"), None);
    }

    #[test]
    fn a_host_without_a_sign_in_has_none() {
        assert_eq!(git_credentials("nobody.invalid"), None);
    }

    /// A real entry of the Credential Manager, made and removed with the
    /// system's own tool.
    #[cfg(windows)]
    #[test]
    fn an_entry_of_the_credential_manager_is_read() {
        let host = format!("glint-test-{}.invalid", std::process::id());
        let cmdkey = |arguments: &[&str]| {
            let status = std::process::Command::new("cmdkey")
                .args(arguments)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
        };
        let target = format!("git:https://{host}");
        cmdkey(&[&format!("/generic:{target}"), "/user:me", "/pass:hunter2"]);
        let found = git_credentials(&host);
        cmdkey(&[&format!("/delete:{target}")]);
        assert_eq!(found, Some(("me".to_owned(), "hunter2".to_owned())));
        assert_eq!(git_credentials(&host), None);
    }
}
