//! A read-only look at a Wayland compositor's registry (CLI-003): connect as
//! any client does, ask which globals it advertises, and hang up. Nothing is
//! bound and nothing is created, and an advertised protocol is no promise that
//! Glint can use it.

use std::ffi::OsStr;

use glint_platform::CapabilityError;

/// A global the compositor advertised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvertisedGlobal {
    /// The registry's interface name.
    pub interface: String,
    /// Its version.
    pub version: u32,
}

/// Every global of the compositor that `WAYLAND_DISPLAY` and
/// `XDG_RUNTIME_DIR` name, sorted by interface. `None` where there is no
/// Wayland to look at: another OS, or no display named. The whole exchange
/// has one deadline of two seconds.
///
/// # Errors
///
/// `invalid-state` when the variables name no socket, `temporary-unavailable`
/// when nothing listens there, `permission-denied`, `timeout`, or
/// `adapter-failure` for an answer that breaks the protocol. None of them
/// repeats the socket's name.
pub fn registry_globals(
    wayland_display: Option<&OsStr>,
    xdg_runtime_dir: Option<&OsStr>,
) -> Option<Result<Vec<AdvertisedGlobal>, CapabilityError>> {
    #[cfg(target_os = "linux")]
    {
        let display = wayland_display.filter(|name| !name.is_empty())?;
        Some(native::globals(display, xdg_runtime_dir))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (wayland_display, xdg_runtime_dir);
        None
    }
}

#[cfg(target_os = "linux")]
mod native {
    use std::ffi::OsStr;
    use std::io::{self, ErrorKind, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use glint_platform::{CapabilityError, CapabilityErrorCode as Code};
    use socket2::{Domain, SockAddr, Socket, Type};

    use super::AdvertisedGlobal;

    const DEADLINE: Duration = Duration::from_secs(2);
    /// Far more than any compositor's registry: each global takes some 40 bytes.
    const MAX_BYTES: usize = 256 * 1024;

    // Object IDs: the display is always 1; the client numbers its own from 2.
    const DISPLAY: u32 = 1;
    const REGISTRY: u32 = 2;
    const CALLBACK: u32 = 3;
    const HEADER: usize = 8;

    pub(super) fn globals(
        display: &OsStr,
        runtime_dir: Option<&OsStr>,
    ) -> Result<Vec<AdvertisedGlobal>, CapabilityError> {
        let until = Instant::now() + DEADLINE;
        let mut stream = connect(&socket_path(display, runtime_dir)?, until)?;
        // wl_display.get_registry, then wl_display.sync: its answer comes
        // after every global that exists now.
        let mut request = Vec::with_capacity(24);
        for word in [
            DISPLAY,
            (12 << 16) | 1,
            REGISTRY,
            DISPLAY,
            12 << 16,
            CALLBACK,
        ] {
            request.extend_from_slice(&word.to_ne_bytes());
        }
        stream
            .set_write_timeout(Some(remaining(until)?))
            .and_then(|()| stream.write_all(&request))
            .map_err(io_error)?;

        let mut globals = Vec::new();
        let mut received = 0;
        loop {
            let mut header = [0; HEADER];
            read(&mut stream, &mut header, until)?;
            let sender = word(&header, 0)?;
            let size_and_opcode = word(&header, 4)?;
            let size = usize::try_from(size_and_opcode >> 16).unwrap_or(0);
            received += size;
            if size < HEADER || !size.is_multiple_of(4) || received > MAX_BYTES {
                return Err(malformed());
            }
            let mut body = vec![0; size - HEADER];
            read(&mut stream, &mut body, until)?;
            match (sender, size_and_opcode & 0xffff) {
                (REGISTRY, 0) => globals.push(global(&body)?),
                (CALLBACK, 0) => break,
                (DISPLAY, 0) => {
                    return Err(error(
                        Code::AdapterFailure,
                        "The compositor refused the registry request",
                    ));
                }
                // A global that went away, or an ID that is free again.
                _ => {}
            }
        }
        globals.sort_by(|a: &AdvertisedGlobal, b| a.interface.cmp(&b.interface));
        Ok(globals)
    }

    /// `WAYLAND_DISPLAY` is a socket name in the runtime directory, or a path.
    fn socket_path(
        display: &OsStr,
        runtime_dir: Option<&OsStr>,
    ) -> Result<PathBuf, CapabilityError> {
        let display = Path::new(display);
        if display.is_absolute() {
            return Ok(display.to_owned());
        }
        runtime_dir
            .map(Path::new)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(display))
            .ok_or_else(|| {
                error(
                    Code::InvalidState,
                    "XDG_RUNTIME_DIR names no directory for the Wayland socket",
                )
            })
    }

    fn connect(path: &Path, until: Instant) -> Result<UnixStream, CapabilityError> {
        let address = SockAddr::unix(path)
            .map_err(|_| error(Code::InvalidState, "Invalid Wayland socket path"))?;
        let socket = Socket::new(Domain::UNIX, Type::STREAM, None).map_err(io_error)?;
        socket
            .connect_timeout(&address, remaining(until)?)
            .map_err(io_error)?;
        Ok(UnixStream::from(OwnedFd::from(socket)))
    }

    /// `wl_registry.global`: a number, the interface and its version.
    fn global(body: &[u8]) -> Result<AdvertisedGlobal, CapabilityError> {
        let length = usize::try_from(word(body, 4)?).map_err(|_| malformed())?;
        let end = 8_usize.checked_add(length).ok_or_else(malformed)?;
        let text = match body.get(8..end) {
            Some([text @ .., 0]) => text,
            _ => return Err(malformed()),
        };
        Ok(AdvertisedGlobal {
            interface: std::str::from_utf8(text)
                .map_err(|_| malformed())?
                .to_owned(),
            version: word(body, end.next_multiple_of(4))?,
        })
    }

    fn word(bytes: &[u8], at: usize) -> Result<u32, CapabilityError> {
        bytes
            .get(at..)
            .and_then(|rest| rest.first_chunk())
            .map(|word| u32::from_ne_bytes(*word))
            .ok_or_else(malformed)
    }

    fn read(
        stream: &mut UnixStream,
        mut buffer: &mut [u8],
        until: Instant,
    ) -> Result<(), CapabilityError> {
        while !buffer.is_empty() {
            stream
                .set_read_timeout(Some(remaining(until)?))
                .map_err(io_error)?;
            match stream.read(buffer) {
                Ok(0) => return Err(io_error(ErrorKind::ConnectionAborted.into())),
                Ok(count) => buffer = &mut buffer[count..],
                Err(failure) if failure.kind() == ErrorKind::Interrupted => {}
                Err(failure) => return Err(io_error(failure)),
            }
        }
        Ok(())
    }

    fn remaining(until: Instant) -> Result<Duration, CapabilityError> {
        until
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io_error(ErrorKind::TimedOut.into()))
    }

    fn malformed() -> CapabilityError {
        error(Code::AdapterFailure, "Invalid Wayland registry answer")
    }

    // Takes the error by value for `map_err`.
    #[allow(clippy::needless_pass_by_value)]
    fn io_error(failure: io::Error) -> CapabilityError {
        match failure.kind() {
            ErrorKind::PermissionDenied => {
                error(Code::PermissionDenied, "Wayland socket access denied")
            }
            ErrorKind::WouldBlock | ErrorKind::TimedOut => {
                error(Code::Timeout, "The compositor did not answer in time")
            }
            _ => error(
                Code::TemporaryUnavailable,
                "No compositor answers on the Wayland socket",
            ),
        }
    }

    fn error(code: Code, message: &'static str) -> CapabilityError {
        CapabilityError::new(code, None, message)
    }
}
