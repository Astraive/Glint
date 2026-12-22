//! The Win32 calls local IPC needs and `interprocess` does not offer:
//! reads and writes with a deadline. The only unsafe code of this crate;
//! every function wraps its calls into a safe one.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_NOT_CONNECTED,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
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
