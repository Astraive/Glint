//! One connection's byte stream, on either side: reads and writes with a
//! deadline, and which client process it belongs to.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;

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
    /// `frame` how long the whole frame may take once started.
    pub(crate) fn frame_reader(&self, quiet: Duration, frame: Duration) -> FrameReader<'_> {
        FrameReader {
            stream: self,
            deadline: Instant::now() + quiet,
            frame: Some(frame),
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
}

impl FrameReader<'_> {
    /// Whether part of a frame was read.
    pub(crate) fn started(&self) -> bool {
        self.frame.is_none()
    }
}

impl Read for FrameReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.stream.read_by(buf, self.deadline)?;
        if read > 0
            && let Some(frame) = self.frame.take()
        {
            // One deadline for the rest: a byte now and then buys no time.
            self.deadline = Instant::now() + frame;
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
