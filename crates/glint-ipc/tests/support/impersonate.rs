//! Running part of a test as somebody else (Windows). While a thread
//! impersonates, Windows checks what it opens against the impersonated
//! token, as it does for a process of that user.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;

use widestring::{U16CString, u16cstr};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetLengthSid, ImpersonateLoggedOnUser, LOGON32_LOGON_NETWORK,
    LOGON32_PROVIDER_DEFAULT, LogonUserW, RevertToSelf, SID_AND_ATTRIBUTES, SecurityImpersonation,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_DUPLICATE, TOKEN_IMPERSONATE,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenImpersonation, TokenIntegrityLevel,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Grants everyone access, whatever their integrity level: what another
/// user's endpoint could look like.
#[allow(dead_code)] // not used by every test target
pub const OPEN_TO_ALL: &str = "D:(A;;GA;;;WD)S:(ML;;NW;;;LW)";

const SE_GROUP_INTEGRITY: u32 = 0x20;

pub struct Identity(OwnedHandle);

fn check(what: &str, ok: i32) {
    assert!(ok != 0, "{what}: {}", io::Error::last_os_error());
}

impl Identity {
    /// The second account of the test host, named by the environment.
    pub fn other_user() -> Self {
        let variable = |name: &str| {
            let value = std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
            U16CString::from_str(value).unwrap()
        };
        let user = variable("GLINT_TEST_OTHER_USER");
        let password = variable("GLINT_TEST_OTHER_PASSWORD");
        let mut token = ptr::null_mut();
        // SAFETY: NUL-terminated strings; `token` is written on success.
        check("log on", unsafe {
            LogonUserW(
                user.as_ptr(),
                u16cstr!(".").as_ptr(),
                password.as_ptr(),
                LOGON32_LOGON_NETWORK,
                LOGON32_PROVIDER_DEFAULT,
                &mut token,
            )
        });
        // SAFETY: just opened and owned by nobody else.
        Self(unsafe { OwnedHandle::from_raw_handle(token) })
    }

    /// The user running the test at low integrity, like a sandboxed webview
    /// process.
    #[allow(dead_code)] // not used by every test target
    pub fn sandboxed() -> Self {
        let mut process = ptr::null_mut();
        let mut token = ptr::null_mut();
        // SAFETY: the tokens are written on success and owned by nobody
        // else.
        let token = unsafe {
            check(
                "open the process token",
                OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut process),
            );
            let process = OwnedHandle::from_raw_handle(process);
            check(
                "duplicate the token",
                DuplicateTokenEx(
                    process.as_raw_handle(),
                    TOKEN_ADJUST_DEFAULT | TOKEN_DUPLICATE | TOKEN_IMPERSONATE | TOKEN_QUERY,
                    ptr::null(),
                    SecurityImpersonation,
                    TokenImpersonation,
                    &mut token,
                ),
            );
            OwnedHandle::from_raw_handle(token)
        };
        let mut low = ptr::null_mut();
        // SAFETY: `low` is a valid SID until freed; the label points to it
        // and its size counts it, as `TokenIntegrityLevel` wants.
        unsafe {
            check(
                "low integrity SID",
                ConvertStringSidToSidW(u16cstr!("S-1-16-4096").as_ptr(), &mut low),
            );
            let label = TOKEN_MANDATORY_LABEL {
                Label: SID_AND_ATTRIBUTES {
                    Sid: low,
                    Attributes: SE_GROUP_INTEGRITY,
                },
            };
            check(
                "lower the token",
                SetTokenInformation(
                    token.as_raw_handle(),
                    TokenIntegrityLevel,
                    (&raw const label).cast(),
                    size_of_val(&label) as u32 + GetLengthSid(low),
                ),
            );
            LocalFree(low);
        }
        Self(token)
    }

    /// Run `act` on this thread as this identity.
    pub fn run<T>(&self, act: impl FnOnce() -> T) -> T {
        // SAFETY: a live token.
        check("impersonate", unsafe {
            ImpersonateLoggedOnUser(self.0.as_raw_handle())
        });
        let result = act();
        // SAFETY: no arguments.
        check("stop impersonating", unsafe { RevertToSelf() });
        result
    }
}
