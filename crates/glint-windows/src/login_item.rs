//! Starting Glint when the user signs in (COR-008), by a value under the
//! user's own `Run` key. Explorer starts it as the user, never elevated, and
//! keeps what the user switched off under Startup apps to itself.

use glint_platform::{LoginItem, PlatformSession};

/// The login item of a Windows session. `None` for another system's.
pub fn login_item(session: &PlatformSession) -> Option<Box<dyn LoginItem>> {
    #[cfg(windows)]
    if session.os() == "windows" {
        return Some(Box::new(native::RunValue(RUN_VALUE)));
    }
    let _ = session;
    None
}

/// The name of the value, which Windows shows next to the program's own.
#[cfg(windows)]
const RUN_VALUE: &str = "Glint";

#[cfg(windows)]
mod native {
    use std::path::Path;

    use glint_platform::{CapabilityError, LoginItem, login_item_error, program_text};
    use windows::Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
        },
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

    pub(super) struct RunValue(pub(super) &'static str);

    impl RunValue {
        fn read(&self) -> Result<Option<String>, CapabilityError> {
            let mut buffer = vec![0u16; 1024];
            loop {
                let mut bytes = u32::try_from(buffer.len() * 2).unwrap_or(u32::MAX);
                // SAFETY: both names are NUL-terminated, and `bytes` is the size
                // of `buffer`, which outlives the call.
                let status = unsafe {
                    RegGetValueW(
                        HKEY_CURRENT_USER,
                        RUN_KEY,
                        &HSTRING::from(self.0),
                        RRF_RT_REG_SZ,
                        None,
                        Some(buffer.as_mut_ptr().cast()),
                        Some(&raw mut bytes),
                    )
                };
                let units = bytes as usize / 2;
                match status {
                    ERROR_SUCCESS => {
                        // The size counts the NUL at the end.
                        let text = &buffer[..units.saturating_sub(1).min(buffer.len())];
                        return Ok(Some(String::from_utf16_lossy(text)));
                    }
                    ERROR_MORE_DATA => buffer.resize(units.max(buffer.len() * 2), 0),
                    ERROR_FILE_NOT_FOUND => return Ok(None),
                    status => return Err(self.error("read", status)),
                }
            }
        }

        fn error(&self, action: &str, status: WIN32_ERROR) -> CapabilityError {
            login_item_error(
                status == ERROR_ACCESS_DENIED,
                format!(
                    "could not {action} {}: {}",
                    self.place(),
                    status.to_hresult().message()
                ),
            )
        }
    }

    impl LoginItem for RunValue {
        fn place(&self) -> String {
            format!(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\{}",
                self.0
            )
        }

        fn register(&self, program: &Path) -> Result<bool, CapabilityError> {
            // A path on Windows has no quotation mark.
            let command = format!("\"{}\"", program_text(program)?);
            if self.read()?.as_deref() == Some(&command) {
                return Ok(false);
            }
            let text: Vec<u16> = command.encode_utf16().chain([0]).collect();
            // SAFETY: both names are NUL-terminated; the size is that of
            // `text`, NUL included, which outlives the call.
            let status = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN_KEY,
                    &HSTRING::from(self.0),
                    REG_SZ.0,
                    Some(text.as_ptr().cast()),
                    u32::try_from(text.len() * 2).unwrap_or(u32::MAX),
                )
            };
            match status {
                ERROR_SUCCESS => Ok(true),
                status => Err(self.error("write", status)),
            }
        }

        fn remove(&self) -> Result<bool, CapabilityError> {
            // SAFETY: both names are NUL-terminated.
            let status =
                unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, &HSTRING::from(self.0)) };
            match status {
                ERROR_SUCCESS => Ok(true),
                ERROR_FILE_NOT_FOUND => Ok(false),
                status => Err(self.error("remove", status)),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// In the real registry of the user who runs the test, under a name
        /// that is not Glint's.
        #[test]
        fn the_value_comes_changes_and_goes() {
            let item = RunValue("Glint test, not a program");
            item.remove().unwrap();
            assert_eq!(item.read().unwrap(), None);
            let long = format!(r"C:\{}\glint-daemon.exe", "ü 1".repeat(500));
            for program in [r"C:\Program Files\A & B\glint-daemon.exe", &long] {
                assert!(item.register(Path::new(program)).unwrap());
                assert!(!item.register(Path::new(program)).unwrap());
                assert_eq!(item.read().unwrap().unwrap(), format!("\"{program}\""));
            }
            assert!(item.remove().unwrap());
            assert!(!item.remove().unwrap());
        }
    }
}
