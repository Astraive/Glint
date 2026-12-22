//! One connection's byte stream, on either side: reads and writes with a
//! deadline, and who is at the other end.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;

use crate::error::{ErrorCode, IpcError};
#[cfg(windows)]
use crate::windows;

/// A connected stream that closes as soon as it is dropped.
///
/// Closing never loses data on the transports used here: bytes already
/// written stay readable by the peer after this side closes. On Windows
/// `interprocess` does not rely on that. It hands every stream that was
/// written to over to one background thread per process, which waits, one
/// stream at a time and without a limit, until the peer has read everything.
/// A single peer that never reads its last frame (the server of a dropped
/// subscription never reads the client's `goodbye`) then keeps every later
/// stream of the process open, so [`Drop`] opts out of that queue.
#[derive(Debug)]
pub(crate) struct Stream(LocalSocketStream);

/// The client process a connection counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ClientId {
    /// By process ID, as the OS reports it.
    Process(u32),
    /// The OS did not say. All such clients share one allowance.
    Unidentified,
}

impl Stream {
    pub(crate) fn new(stream: LocalSocketStream) -> Self {
        Self(stream)
    }

    /// Read, giving up with `TimedOut` at `deadline`.
    #[cfg(windows)]
    fn read_by(&self, buf: &mut [u8], deadline: Instant) -> io::Result<usize> {
        windows::read(self.handle(), buf, deadline)
    }

    /// Write, giving up with `TimedOut` at `deadline`.
    #[cfg(windows)]
    fn write_by(&self, buf: &[u8], deadline: Instant) -> io::Result<usize> {
        windows::write(self.handle(), buf, deadline)
    }

    #[cfg(unix)]
    fn read_by(&self, buf: &mut [u8], deadline: Instant) -> io::Result<usize> {
        let left = time_left(deadline)?;
        ignore_gone(self.0.set_recv_timeout(Some(left)))?;
        (&self.0).read(buf).map_err(timed_out)
    }

    #[cfg(unix)]
    fn write_by(&self, buf: &[u8], deadline: Instant) -> io::Result<usize> {
        let left = time_left(deadline)?;
        ignore_gone(self.0.set_send_timeout(Some(left)))?;
        (&self.0).write(buf).map_err(timed_out)
    }

    /// Read one frame: `quiet` is how long the peer may take to start it,
    /// `frame` how long the whole frame may take once started. Without
    /// `frame` the peer has `quiet` for both together.
    pub(crate) fn frame_reader(&self, quiet: Duration, frame: Option<Duration>) -> FrameReader<'_> {
        FrameReader {
            stream: self,
            deadline: Instant::now() + quiet,
            frame,
            started: false,
        }
    }

    /// Write within `limit`.
    pub(crate) fn writer(&self, limit: Duration) -> DeadlineWriter<'_> {
        DeadlineWriter {
            stream: self,
            deadline: Instant::now() + limit,
        }
    }

    /// Which client process this server-side stream belongs to.
    pub(crate) fn client_id(&self) -> ClientId {
        self.client_pid()
            .filter(|pid| *pid != 0)
            .map_or(ClientId::Unidentified, ClientId::Process)
    }

    /// Refuse a client that acts as another user than this process. The
    /// endpoint's permissions keep other users out already; this also stops
    /// one that gets past them, such as root on Unix. Call it once a frame
    /// was read (Windows knows the client's user only then) and before
    /// acting on that frame.
    ///
    /// # Errors
    ///
    /// `GLINT_IPC_PERMISSION_DENIED`, also when the user cannot be told.
    pub(crate) fn verify_client(&self) -> Result<(), IpcError> {
        match self.client_is_current_user() {
            Ok(true) => Ok(()),
            Ok(false) => Err(IpcError::new(
                ErrorCode::PermissionDenied,
                "the core serves only the user it runs as",
            )),
            Err(error) => Err(IpcError::new(
                ErrorCode::PermissionDenied,
                format!("the core could not tell which user is asking: {error}"),
            )),
        }
    }

    /// Refuse a server that runs as another user than this process, before
    /// anything is sent to it.
    ///
    /// # Errors
    ///
    /// `GLINT_IPC_PERMISSION_DENIED` for another user's server,
    /// `GLINT_IPC_UNAVAILABLE` when its user cannot be told (it is gone).
    pub(crate) fn verify_server(&self) -> Result<(), IpcError> {
        match self.server_is_current_user() {
            Ok(true) => Ok(()),
            Ok(false) => Err(IpcError::new(
                ErrorCode::PermissionDenied,
                "the endpoint is served by another user",
            )),
            Err(error) => Err(IpcError::new(
                ErrorCode::Unavailable,
                format!("could not tell which user serves the endpoint: {error}"),
            )),
        }
    }
}

#[cfg(windows)]
impl Stream {
    fn handle(&self) -> std::os::windows::io::BorrowedHandle<'_> {
        use std::os::windows::io::AsHandle;

        let LocalSocketStream::NamedPipe(pipe) = &self.0;
        pipe.as_handle()
    }

    fn client_pid(&self) -> Option<u32> {
        self.0.peer_creds().ok()?.pid()
    }

    fn client_is_current_user(&self) -> io::Result<bool> {
        Ok(windows::client_user(self.handle())? == windows::current_user()?)
    }

    fn server_is_current_user(&self) -> io::Result<bool> {
        Ok(windows::owner(self.handle())? == windows::current_user()?)
    }
}

#[cfg(unix)]
impl Stream {
    #[cfg(target_os = "macos")]
    fn client_pid(&self) -> Option<u32> {
        use nix::sys::socket::{getsockopt, sockopt::LocalPeerPid};

        let LocalSocketStream::UdSocket(socket) = &self.0;
        u32::try_from(getsockopt(socket.inner(), LocalPeerPid).ok()?).ok()
    }

    #[cfg(not(target_os = "macos"))]
    fn client_pid(&self) -> Option<u32> {
        u32::try_from(self.0.peer_creds().ok()?.pid()?).ok()
    }

    /// Both ends' credentials are the ones they connected or listened with.
    fn peer_is_current_user(&self) -> io::Result<bool> {
        let peer = self.0.peer_creds()?.euid();
        Ok(peer == Some(nix::unistd::geteuid().as_raw()))
    }

    fn client_is_current_user(&self) -> io::Result<bool> {
        self.peer_is_current_user()
    }

    fn server_is_current_user(&self) -> io::Result<bool> {
        self.peer_is_current_user()
    }
}

#[cfg(unix)]
fn time_left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(left)
}

/// macOS refuses to set a timeout on a socket whose peer has closed. Reading
/// or writing it cannot block either, so go on.
#[cfg(unix)]
fn ignore_gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(()),
        result => result,
    }
}

/// An expired socket timeout is reported as `WouldBlock`.
#[cfg(unix)]
fn timed_out(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::WouldBlock {
        io::ErrorKind::TimedOut.into()
    } else {
        error
    }
}

#[cfg(windows)]
impl Drop for Stream {
    fn drop(&mut self) {
        let LocalSocketStream::NamedPipe(pipe) = &self.0;
        pipe.inner().assume_flushed();
    }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&self.0).read(buf)
    }
}

impl Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&self.0).flush()
    }
}

/// See [`Stream::frame_reader`].
pub(crate) struct FrameReader<'a> {
    stream: &'a Stream,
    deadline: Instant,
    /// Taken when the first byte arrives.
    frame: Option<Duration>,
    started: bool,
}

impl FrameReader<'_> {
    /// Whether part of a frame was read.
    pub(crate) fn started(&self) -> bool {
        self.started
    }
}

impl Read for FrameReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.stream.read_by(buf, self.deadline)?;
        if read > 0 {
            self.started = true;
            // One deadline for the rest: a byte now and then buys no time.
            if let Some(frame) = self.frame.take() {
                self.deadline = Instant::now() + frame;
            }
        }
        Ok(read)
    }
}

/// See [`Stream::writer`].
pub(crate) struct DeadlineWriter<'a> {
    stream: &'a Stream,
    deadline: Instant,
}

impl Write for DeadlineWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write_by(buf, self.deadline)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[allow(unsafe_code)]
#[path = "../tests/support/impersonate.rs"]
mod impersonate;

/// The endpoint's permissions keep other users out, so the server's own
/// check is tested on a pipe that lets them in.
#[cfg(all(test, windows))]
mod tests {
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions};
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;

    use super::*;
    use crate::stream::impersonate::{Identity, OPEN_TO_ALL};

    #[test]
    #[ignore = "needs a second account in GLINT_TEST_OTHER_USER and GLINT_TEST_OTHER_PASSWORD"]
    fn a_client_acting_as_another_user_is_refused() {
        let pipe = format!("glint-ipc-test-{}", std::process::id());
        let name = || pipe.as_str().to_ns_name::<GenericNamespaced>().unwrap();
        let sddl = widestring::U16CString::from_str(OPEN_TO_ALL).unwrap();
        let listener = ListenerOptions::new()
            .name(name())
            .security_descriptor(SecurityDescriptor::deserialize(&sddl).unwrap())
            .create_sync()
            .unwrap();
        let connect = || {
            let client = Stream::new(LocalSocketStream::connect(name()).unwrap());
            (&client).write_all(b"x").unwrap();
            client
        };
        let verified = |client: Stream| {
            let server = Stream::new(listener.accept().unwrap());
            (&server).read_exact(&mut [0]).unwrap();
            let result = server.verify_client();
            drop(client);
            result
        };
        verified(connect()).unwrap();
        let error = verified(Identity::other_user().run(connect)).unwrap_err();
        assert_eq!(error.code(), ErrorCode::PermissionDenied);
        // Refused for who it is, not because Windows would not tell.
        assert_eq!(error.message(), "the core serves only the user it runs as");
    }
}
