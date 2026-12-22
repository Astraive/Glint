//! Read-only Hyprland IPC. The caller must select a trusted instance directory;
//! discovery metadata is not authorization. No environment lookup, process
//! execution, host wiring, or compositor mutations are provided by this module.
//!
//! The protocol surface models [Hyprland 0.51.0 IPC](https://wiki.hypr.land/0.51.0/ipc/).
//! Real compositor compatibility has not been verified.

use std::path::Path;

use glint_platform::CapabilityError;
#[cfg(target_os = "linux")]
use serde::Deserialize;

/// One read-only collection of current monitors, workspaces, and windows.
///
/// Each collection comes from a fresh command reply. The compositor does not
/// offer a single atomic snapshot across these three queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyprlandSnapshot {
    /// The reported monitors.
    pub monitors: Vec<HyprlandMonitor>,
    /// The reported workspaces.
    pub workspaces: Vec<HyprlandWorkspace>,
    /// The reported mapped windows.
    pub windows: Vec<HyprlandWindow>,
}

/// Minimal monitor state. Description, make, model and serial are not retained.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(target_os = "linux", derive(Deserialize))]
pub struct HyprlandMonitor {
    /// Session-local monitor ID.
    pub id: i64,
    /// Connector name.
    pub name: String,
    /// Active workspace ID as reported by Hyprland.
    #[cfg_attr(
        target_os = "linux",
        serde(rename = "activeWorkspace", deserialize_with = "native::workspace_id")
    )]
    pub active_workspace_id: i64,
    /// Whether this monitor is focused.
    pub focused: bool,
}

/// Minimal workspace state.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(target_os = "linux", derive(Deserialize))]
pub struct HyprlandWorkspace {
    /// Session-local workspace ID.
    pub id: i64,
    /// The compositor's workspace label.
    pub name: String,
    /// Monitor ID, or none if the compositor does not report an association.
    #[cfg_attr(target_os = "linux", serde(rename = "monitorID"))]
    pub monitor_id: Option<i64>,
}

/// Minimal window state. Titles, app classes and process IDs are not retained.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(target_os = "linux", derive(Deserialize))]
pub struct HyprlandWindow {
    /// Ephemeral address as reported by Hyprland; not a persistent identifier.
    pub address: String,
    /// Session-local workspace ID as reported by Hyprland.
    #[cfg_attr(
        target_os = "linux",
        serde(rename = "workspace", deserialize_with = "native::workspace_id")
    )]
    pub workspace_id: i64,
    /// Session-local monitor ID as reported by Hyprland.
    #[cfg_attr(target_os = "linux", serde(rename = "monitor"))]
    pub monitor_id: i64,
}

/// A collection that may have changed. These are invalidation hints, not
/// deltas: refresh from the command socket rather than replaying event payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HyprlandChange {
    /// Monitors or monitor focus changed.
    Monitors,
    /// Workspace state changed.
    Workspaces,
    /// Windows or window focus changed.
    Windows,
}

/// An update from a single subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HyprlandUpdate {
    /// Fresh command replies for the initial connection or a reconnect.
    Snapshot(HyprlandSnapshot),
    /// The current event stream reported a recognized change.
    Changed(HyprlandChange),
}

/// Explicitly configured, read-only Hyprland client.
#[derive(Clone)]
pub struct HyprlandProvider {
    #[cfg(target_os = "linux")]
    instance_dir: std::path::PathBuf,
    #[cfg(all(target_os = "linux", test))]
    fixture: Option<native::FixtureConnector>,
}

impl HyprlandProvider {
    /// Configure the two documented socket names within a caller-selected
    /// absolute instance directory. This does not open or authenticate them;
    /// the caller must trust the directory and choose it outside untrusted
    /// theme input. Configuration never looks for another instance.
    pub fn new(instance_dir: impl AsRef<Path>) -> Result<Self, CapabilityError> {
        #[cfg(target_os = "linux")]
        {
            native::provider(instance_dir.as_ref())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = instance_dir;
            Err(unsupported())
        }
    }

    /// Read fresh state using the command socket within one bounded deadline.
    /// This is blocking I/O; call it off the UI/event-loop thread.
    pub fn snapshot(&self) -> Result<HyprlandSnapshot, CapabilityError> {
        #[cfg(target_os = "linux")]
        {
            self.read_snapshot(native::deadline())
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(unsupported())
        }
    }

    /// Connect to the event socket and obtain initial state via the command
    /// socket. The first update is always a snapshot, never a queued event.
    /// This is blocking I/O; call it off the UI/event-loop thread.
    pub fn subscribe(&self) -> Result<HyprlandSubscription, CapabilityError> {
        #[cfg(target_os = "linux")]
        {
            self.open_subscription()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(unsupported())
        }
    }
}

/// Pull-driven event stream. No worker, unbounded queue or cached snapshot is
/// kept across failures. A returned error invalidates previously observed state.
pub struct HyprlandSubscription {
    #[cfg(target_os = "linux")]
    inner: native::Subscription,
    #[cfg(not(target_os = "linux"))]
    _private: (),
}

impl HyprlandSubscription {
    /// Receive the next update within a bounded wait; `Ok(None)` means the
    /// connected stream supplied no complete, recognized event. EOF and
    /// other stream failures return a typed error. The next call reconnects
    /// after a short wait and yields a fresh snapshot, or another typed error.
    /// This is blocking I/O; call it off the UI/event-loop thread.
    pub fn next_update(&mut self) -> Result<Option<HyprlandUpdate>, CapabilityError> {
        #[cfg(target_os = "linux")]
        {
            self.inner.next_update()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(unsupported())
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn unsupported() -> CapabilityError {
    CapabilityError::new(
        glint_platform::CapabilityErrorCode::UnsupportedPlatform,
        None,
        "Hyprland IPC is available only on Linux",
    )
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use glint_platform::CapabilityErrorCode as Code;
    use serde::{Deserializer, de::DeserializeOwned};
    use socket2::{Domain, SockAddr, Socket, Type};
    use std::{
        io::{self, ErrorKind, Read, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
        path::Component,
        time::{Duration, Instant},
    };

    const COMMAND_SOCKET: &str = ".socket.sock";
    const EVENT_SOCKET: &str = ".socket2.sock";
    const IO_TIMEOUT: Duration = Duration::from_secs(2);
    const EVENT_WAIT: Duration = Duration::from_millis(500);
    const RETRY_WAIT: Duration = Duration::from_millis(150);
    const MAX_REPLY: usize = 2 * 1024 * 1024;
    const MAX_EVENT: usize = 16 * 1024;
    const CHUNK: usize = 4096;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(super) enum Endpoint {
        Command,
        Events,
    }

    impl Endpoint {
        fn filename(self) -> &'static str {
            match self {
                Self::Command => COMMAND_SOCKET,
                Self::Events => EVENT_SOCKET,
            }
        }
    }

    pub(super) trait Wire: Send {
        fn send(&mut self, bytes: &[u8], until: Instant) -> Result<(), CapabilityError>;
        fn receive(&mut self, bytes: &mut [u8], until: Instant) -> Result<usize, CapabilityError>;
    }

    impl Wire for UnixStream {
        fn send(&mut self, bytes: &[u8], until: Instant) -> Result<(), CapabilityError> {
            write_request(self, bytes, until)
        }

        fn receive(&mut self, bytes: &mut [u8], until: Instant) -> Result<usize, CapabilityError> {
            read(self, bytes, until)
        }
    }

    #[cfg(test)]
    pub(super) type FixtureConnector =
        std::sync::Arc<dyn Fn(Endpoint) -> Result<Box<dyn Wire>, CapabilityError> + Send + Sync>;

    // No caller-controlled request strings, batching, dispatch, or execution.
    enum Query {
        Monitors,
        Workspaces,
        Clients,
    }

    impl Query {
        fn request(&self) -> &'static [u8] {
            match self {
                Self::Monitors => b"j/monitors",
                Self::Workspaces => b"j/workspaces",
                Self::Clients => b"j/clients",
            }
        }
    }

    pub(super) fn provider(path: &Path) -> Result<HyprlandProvider, CapabilityError> {
        if !path.is_absolute()
            || !path
                .components()
                .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
            || path.file_name().is_none()
        {
            return Err(error(
                Code::InvalidState,
                "Expected an absolute Hyprland instance directory",
            ));
        }
        Ok(HyprlandProvider {
            instance_dir: path.to_path_buf(),
            #[cfg(test)]
            fixture: None,
        })
    }

    impl HyprlandProvider {
        fn connect(
            &self,
            endpoint: Endpoint,
            until: Instant,
        ) -> Result<Box<dyn Wire>, CapabilityError> {
            #[cfg(test)]
            if let Some(fixture) = &self.fixture {
                return fixture(endpoint);
            }
            connect(&self.instance_dir.join(endpoint.filename()), until)
                .map(|socket| Box::new(socket) as Box<dyn Wire>)
        }

        pub(super) fn read_snapshot(
            &self,
            until: Instant,
        ) -> Result<HyprlandSnapshot, CapabilityError> {
            Ok(HyprlandSnapshot {
                monitors: self.query(Query::Monitors, until)?,
                workspaces: self.query(Query::Workspaces, until)?,
                windows: self.query(Query::Clients, until)?,
            })
        }

        fn query<T: DeserializeOwned>(
            &self,
            query: Query,
            until: Instant,
        ) -> Result<T, CapabilityError> {
            let mut stream = self.connect(Endpoint::Command, until)?;
            stream.send(query.request(), until)?;
            let mut response = Vec::new();
            let mut chunk = [0; CHUNK];
            loop {
                let count = stream.receive(&mut chunk, until)?;
                if count == 0 {
                    break;
                }
                if response.len() + count > MAX_REPLY {
                    return Err(error(
                        Code::AdapterFailure,
                        "Hyprland command reply exceeds the limit",
                    ));
                }
                response.extend_from_slice(&chunk[..count]);
            }
            serde_json::from_slice(&response)
                .map_err(|_| error(Code::AdapterFailure, "Invalid Hyprland command reply"))
        }

        pub(super) fn open_subscription(&self) -> Result<HyprlandSubscription, CapabilityError> {
            let (stream, snapshot) = self.connect_and_snapshot()?;
            Ok(HyprlandSubscription {
                inner: Subscription {
                    provider: self.clone(),
                    stream: Some(stream),
                    first: Some(snapshot),
                },
            })
        }

        fn connect_and_snapshot(&self) -> Result<(EventStream, HyprlandSnapshot), CapabilityError> {
            // Listen first so the socket can queue changes during the snapshot.
            // Queued notifications are invalidations only, never applied as deltas.
            let until = deadline();
            let socket = self.connect(Endpoint::Events, until)?;
            let snapshot = self.read_snapshot(until)?;
            Ok((
                EventStream {
                    socket,
                    pending: Vec::new(),
                },
                snapshot,
            ))
        }
    }

    pub(super) struct Subscription {
        provider: HyprlandProvider,
        stream: Option<EventStream>,
        first: Option<HyprlandSnapshot>,
    }

    impl Subscription {
        pub(super) fn next_update(&mut self) -> Result<Option<HyprlandUpdate>, CapabilityError> {
            if let Some(snapshot) = self.first.take() {
                return Ok(Some(HyprlandUpdate::Snapshot(snapshot)));
            }
            if let Some(stream) = &mut self.stream {
                let next = stream.next_within(Instant::now() + EVENT_WAIT);
                if next.is_err() {
                    // Retire the connection and its partial frame immediately.
                    self.stream = None;
                }
                return next.map(|event| event.map(HyprlandUpdate::Changed));
            }

            // One retry per call; no hidden loop or hot reconnect after failure.
            std::thread::sleep(RETRY_WAIT);
            let (stream, snapshot) = self.provider.connect_and_snapshot()?;
            self.stream = Some(stream);
            Ok(Some(HyprlandUpdate::Snapshot(snapshot)))
        }
    }

    struct EventStream {
        socket: Box<dyn Wire>,
        pending: Vec<u8>,
    }

    impl EventStream {
        fn next_within(
            &mut self,
            until: Instant,
        ) -> Result<Option<HyprlandChange>, CapabilityError> {
            loop {
                if let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') {
                    if end > MAX_EVENT {
                        return Err(oversized_event());
                    }
                    let change = event(&self.pending[..end])?;
                    self.pending.drain(..=end);
                    if change.is_some() {
                        return Ok(change);
                    }
                } else {
                    if self.pending.len() > MAX_EVENT {
                        return Err(oversized_event());
                    }
                    let mut chunk = [0; CHUNK];
                    let count = match self.socket.receive(&mut chunk, until) {
                        Ok(count) => count,
                        Err(failure) if failure.code() == Code::Timeout => return Ok(None),
                        Err(failure) => return Err(failure),
                    };
                    if count == 0 {
                        return Err(error(
                            Code::TemporaryUnavailable,
                            "Hyprland event stream closed",
                        ));
                    }
                    self.pending.extend_from_slice(&chunk[..count]);
                }
            }
        }
    }

    fn event(bytes: &[u8]) -> Result<Option<HyprlandChange>, CapabilityError> {
        let invalid = || error(Code::AdapterFailure, "Invalid Hyprland event frame");
        let frame = std::str::from_utf8(bytes).map_err(|_| invalid())?;
        let (name, _payload) = frame.split_once(">>").ok_or_else(invalid)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err(invalid());
        }
        Ok(match name {
            "focusedmon" | "focusedmonv2" | "monitoradded" | "monitoraddedv2"
            | "monitorremoved" | "monitorremovedv2" => Some(HyprlandChange::Monitors),
            "workspace" | "workspacev2" | "createworkspace" | "createworkspacev2"
            | "destroyworkspace" | "destroyworkspacev2" | "moveworkspace" | "moveworkspacev2"
            | "renameworkspace" | "activespecial" | "activespecialv2" => {
                Some(HyprlandChange::Workspaces)
            }
            "openwindow" | "closewindow" | "movewindow" | "movewindowv2" | "activewindow"
            | "activewindowv2" | "minimize" => Some(HyprlandChange::Windows),
            _ => None,
        })
    }

    pub(super) fn workspace_id<'de, D: Deserializer<'de>>(value: D) -> Result<i64, D::Error> {
        #[derive(Deserialize)]
        struct WorkspaceRef {
            id: i64,
        }
        Ok(WorkspaceRef::deserialize(value)?.id)
    }

    pub(super) fn deadline() -> Instant {
        Instant::now() + IO_TIMEOUT
    }

    fn remaining(until: Instant) -> Result<Duration, CapabilityError> {
        until
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| error(Code::Timeout, "Hyprland IPC deadline elapsed"))
    }

    fn connect(path: &Path, until: Instant) -> Result<UnixStream, CapabilityError> {
        let address = SockAddr::unix(path)
            .map_err(|_| error(Code::InvalidState, "Invalid Hyprland socket path"))?;
        let socket = Socket::new(Domain::UNIX, Type::STREAM, None).map_err(io_error)?;
        socket
            .connect_timeout(&address, remaining(until)?)
            .map_err(io_error)?;
        socket.peer_addr().map_err(io_error)?;
        let descriptor = OwnedFd::from(socket);
        Ok(UnixStream::from(descriptor))
    }

    fn write_request(
        stream: &mut UnixStream,
        mut bytes: &[u8],
        until: Instant,
    ) -> Result<(), CapabilityError> {
        while !bytes.is_empty() {
            stream
                .set_write_timeout(Some(remaining(until)?))
                .map_err(io_error)?;
            match stream.write(bytes) {
                Ok(0) => {
                    return Err(error(
                        Code::TemporaryUnavailable,
                        "Hyprland command stream closed",
                    ));
                }
                Ok(written) => bytes = &bytes[written..],
                Err(failure) if failure.kind() == ErrorKind::Interrupted => continue,
                Err(failure) => return Err(io_error(failure)),
            }
        }
        Ok(())
    }

    fn read(
        stream: &mut UnixStream,
        bytes: &mut [u8],
        until: Instant,
    ) -> Result<usize, CapabilityError> {
        loop {
            stream
                .set_read_timeout(Some(remaining(until)?))
                .map_err(io_error)?;
            match stream.read(bytes) {
                Ok(count) => return Ok(count),
                Err(failure) if failure.kind() == ErrorKind::Interrupted => continue,
                Err(failure) => return Err(io_error(failure)),
            }
        }
    }

    fn io_error(failure: io::Error) -> CapabilityError {
        match failure.kind() {
            ErrorKind::PermissionDenied => {
                error(Code::PermissionDenied, "Hyprland IPC access denied")
            }
            ErrorKind::NotFound
            | ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::BrokenPipe
            | ErrorKind::NotConnected => error(
                Code::TemporaryUnavailable,
                "Hyprland IPC endpoint unavailable",
            ),
            ErrorKind::WouldBlock | ErrorKind::TimedOut => {
                error(Code::Timeout, "Hyprland IPC deadline elapsed")
            }
            _ => error(Code::AdapterFailure, "Hyprland IPC I/O failed"),
        }
    }

    fn oversized_event() -> CapabilityError {
        error(
            Code::AdapterFailure,
            "Hyprland event frame exceeds the limit",
        )
    }

    fn error(code: Code, message: &'static str) -> CapabilityError {
        CapabilityError::new(code, None, message)
    }
}

#[cfg(all(target_os = "linux", test))]
mod fixture_tests;
