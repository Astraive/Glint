//! One connection's byte stream, on either side.

use std::io::{self, Read, Write};

use interprocess::local_socket::prelude::*;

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

impl Stream {
    pub(crate) fn new(stream: LocalSocketStream) -> Self {
        Self(stream)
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
