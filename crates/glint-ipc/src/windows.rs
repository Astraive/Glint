//! The Win32 calls local IPC needs and `interprocess` does not offer:
//! reads and writes with a deadline, and who is at the other end of a pipe.
//! The only unsafe code of this crate; every function wraps its calls into a
//! safe one.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::time::Instant;

use widestring::U16CStr;
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_NOT_CONNECTED,
    LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, RevertToSelf, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
    WaitForSingleObject,
};
use windows_sys::core::BOOL;

fn check(ok: BOOL) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn is(error: &io::Error, code: u32) -> bool {
    error.raw_os_error() == i32::try_from(code).ok()
}

/// Read from an overlapped `pipe`, giving up with `TimedOut` at `deadline`.
/// Zero bytes: the peer closed.
pub(crate) fn read(
    pipe: BorrowedHandle<'_>,
    buf: &mut [u8],
    deadline: Instant,
) -> io::Result<usize> {
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    let start = |state| {
        // SAFETY: `overlapped` returns only once the operation is over, and
        // `buf` and `state` outlive it.
        unsafe {
            ReadFile(
                pipe.as_raw_handle(),
                buf.as_mut_ptr(),
                len,
                ptr::null_mut(),
                state,
            )
        }
    };
    match overlapped(pipe, deadline, start) {
        Err(error) if is(&error, ERROR_BROKEN_PIPE) || is(&error, ERROR_PIPE_NOT_CONNECTED) => {
            Ok(0)
        }
        result => result,
    }
}

/// Write to an overlapped `pipe`, giving up with `TimedOut` at `deadline`.
pub(crate) fn write(pipe: BorrowedHandle<'_>, buf: &[u8], deadline: Instant) -> io::Result<usize> {
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    overlapped(pipe, deadline, |state| {
        // SAFETY: as in `read`.
        unsafe {
            WriteFile(
                pipe.as_raw_handle(),
                buf.as_ptr(),
                len,
                ptr::null_mut(),
                state,
            )
        }
    })
}

/// Run one overlapped operation to its end: completed, failed, or cancelled
/// at `deadline`. Returns the bytes moved.
fn overlapped(
    pipe: BorrowedHandle<'_>,
    deadline: Instant,
    start: impl FnOnce(*mut OVERLAPPED) -> BOOL,
) -> io::Result<usize> {
    // SAFETY: a manual-reset, unnamed event; no pointer is passed.
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just created and owned by nobody else.
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    let mut state = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..OVERLAPPED::default()
    };
    let state = &raw mut state;
    let mut expired = false;
    if start(state) == 0 {
        let error = io::Error::last_os_error();
        if !is(&error, ERROR_IO_PENDING) {
            return Err(error);
        }
        if !signalled(&event, deadline) {
            expired = true;
            // SAFETY: cancels only the operation started with `state`. It
            // fails when that one has just ended, which is fine.
            unsafe { CancelIoEx(pipe.as_raw_handle(), state) };
        }
    }
    let mut moved = 0;
    // SAFETY: waits until the operation, cancelled or not, is over, so the
    // kernel uses neither `state` nor the caller's buffer afterwards.
    match check(unsafe { GetOverlappedResult(pipe.as_raw_handle(), state, &mut moved, 1) }) {
        // Bytes that arrived just before the cancellation are not lost.
        Ok(()) => Ok(moved as usize),
        Err(error) if expired && is(&error, ERROR_OPERATION_ABORTED) => {
            Err(io::ErrorKind::TimedOut.into())
        }
        Err(error) => Err(error),
    }
}

fn signalled(event: &OwnedHandle, deadline: Instant) -> bool {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let millis = u32::try_from(left.as_nanos().div_ceil(1_000_000)).unwrap_or(u32::MAX - 1);
        // SAFETY: `event` is a live event handle.
        match unsafe { WaitForSingleObject(event.as_raw_handle(), millis) } {
            WAIT_OBJECT_0 => return true,
            WAIT_TIMEOUT if !left.is_zero() => {}
            _ => return false,
        }
    }
}

/// The user running this process, as a SID string.
pub(crate) fn current_user() -> io::Result<String> {
    let mut token = ptr::null_mut();
    // SAFETY: the pseudo handle needs no closing; `token` is written on
    // success only.
    check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    // SAFETY: just opened and owned by nobody else.
    token_user(&unsafe { OwnedHandle::from_raw_handle(token) })
}

/// The user the client of a server-side `pipe` acts as, as a SID string.
/// Taken from the client's own token, so it cannot be claimed or go stale
/// like a process ID. Windows records that token when the client writes, so
/// something must have been read from the pipe first.
pub(crate) fn client_user(pipe: BorrowedHandle<'_>) -> io::Result<String> {
    // SAFETY: `pipe` is a live pipe handle.
    check(unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) })?;
    let mut token = ptr::null_mut();
    // Opened as this process, not as the client: the client may only allow
    // to be identified.
    // SAFETY: the pseudo handle needs no closing; `token` is written on
    // success only.
    let opened = check(unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) });
    // SAFETY: no arguments. A thread stuck with the client's identity must
    // not go on.
    if unsafe { RevertToSelf() } == 0 {
        std::process::abort();
    }
    opened?;
    // SAFETY: just opened and owned by nobody else.
    token_user(&unsafe { OwnedHandle::from_raw_handle(token) })
}

/// The owner of a `pipe`, as a SID string. Only a privileged process can make
/// another user the owner of what it creates.
pub(crate) fn owner(pipe: BorrowedHandle<'_>) -> io::Result<String> {
    let mut owner = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    // SAFETY: the two results wanted are written on success; the others are
    // optional.
    let code = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    if code != 0 {
        return Err(i32::try_from(code).map_or_else(
            |_| io::ErrorKind::Other.into(),
            io::Error::from_raw_os_error,
        ));
    }
    // SAFETY: the owner's SID, inside `descriptor`.
    let owner = unsafe { sid_string(owner) };
    // SAFETY: allocated by `GetSecurityInfo`; `owner` is a copy by now.
    unsafe { LocalFree(descriptor) };
    owner
}

fn token_user(token: &OwnedHandle) -> io::Result<String> {
    // A `TOKEN_USER` and the SID it points to (at most 68 bytes), aligned.
    let mut buffer = [0_u64; 16];
    let mut needed = 0;
    // SAFETY: the buffer is writable for the size given.
    check(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut needed,
        )
    })?;
    // SAFETY: filled with a `TOKEN_USER`, for which it is aligned.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    // SAFETY: the user's SID, inside `buffer`.
    unsafe { sid_string(user.User.Sid) }
}

/// # Safety
///
/// `sid` must point to a valid SID.
unsafe fn sid_string(sid: PSID) -> io::Result<String> {
    let mut text = ptr::null_mut();
    // SAFETY: a valid SID, by contract; `text` is written on success only.
    check(unsafe { ConvertSidToStringSidW(sid, &mut text) })?;
    // SAFETY: a NUL-terminated string, freed below after it was copied.
    let string = unsafe { U16CStr::from_ptr_str(text) }.to_string_lossy();
    // SAFETY: allocated by `ConvertSidToStringSidW`.
    unsafe { LocalFree(text.cast()) };
    Ok(string)
}
