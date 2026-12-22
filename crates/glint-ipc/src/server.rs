//! The IPC server: accepts connections on the endpoint, answers typed
//! requests from the [`Hub`]'s snapshot and streams subscriptions.
//!
//! Reads never reach the daemon: they are answered from the published
//! snapshot, so the daemon stays the only holder of state. Actions are
//! handed to the host's [`Control`]: [`GlintRequest::Shutdown`] and the
//! typed theme operations (CLI-006), which the host runs on the daemon.
//!
//! Bounds: request frames up to [`MAX_REQUEST_BYTES`], response frames up
//! to [`MAX_RESPONSE_BYTES`] (a larger response becomes
//! `GLINT_IPC_INTERNAL`), at most [`ServerOptions::max_connections`]
//! connections in all and [`ServerOptions::max_connections_per_client`] from
//! one client process (the next one gets `GLINT_IPC_BUSY` and is closed),
//! and a bounded queue per subscriber (a lagging subscriber gets a fresh
//! snapshot instead of unbounded buffering).
//!
//! Deadlines (COR-009): a client that stalls inside a frame, stays silent
//! between requests or stops reading is dropped, with `GLINT_IPC_TIMEOUT`
//! where it can still be told. Time the host spends on a request does not
//! count. [`ConnectionCounts`] in the status reply says how often each of
//! these happened, never who or what was involved.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use glint_storage::GlintPaths;
use interprocess::local_socket::prelude::*;

use crate::codec::{
    self, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, decode_client_frame, encode_frame, read_frame,
};
use crate::endpoint::{self, Endpoint};
use crate::error::{ErrorCode, IpcError};
use crate::hub::{DEFAULT_QUEUE_CAPACITY, Hub, Next, Subscriber};
use crate::protocol::{
    ClientFrame, ConnectionCounts, GlintRequest, Outcome, ResponseBody, ResponseEnvelope,
    SUPPORTED_VERSIONS, ServerFrame, ShutdownReply, SnapshotReply, StatusReply, StreamEvent,
    Welcome,
};
use crate::stream::{ClientId, Stream};

/// Actions the host performs for the server.
pub trait Control: Send + Sync + 'static {
    /// Request a clean shutdown. Returns `true` when this call initiated
    /// it, `false` when one was already requested.
    ///
    /// # Errors
    ///
    /// An [`IpcError`] when the host refuses.
    fn shutdown(&self) -> Result<bool, IpcError>;

    /// Perform a theme operation ([`GlintRequest::is_operation`]) on the
    /// state authority and return its typed reply. The host publishes any
    /// state change to the hub before returning, so a client reading after
    /// the reply sees it.
    ///
    /// The default refuses with `GLINT_IPC_OPERATION_UNSUPPORTED`: a host
    /// that does not own state never mutates it.
    ///
    /// # Errors
    ///
    /// `GLINT_IPC_OPERATION_FAILED` with the component's code, or the
    /// host's unavailable / timeout error.
    fn operate(&self, request: &GlintRequest) -> Result<ResponseBody, IpcError> {
        Err(IpcError::new(
            ErrorCode::OperationUnsupported,
            format!(
                "this server does not perform `{}` operations",
                request.type_name()
            ),
        ))
    }
}

/// Server tuning.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ServerOptions {
    /// The server's name in the [`Welcome`] (`glint-daemon/0.0.0`).
    pub server_name: String,
    /// Most concurrent connections.
    pub max_connections: usize,
    /// Most concurrent connections from one client process, so that no
    /// single one can keep the others out. Clients whose process the OS does
    /// not name share one such allowance.
    pub max_connections_per_client: usize,
    /// How long a client may take to complete its handshake, and any later
    /// frame once it has started it.
    pub read_timeout: Duration,
    /// How long a connection may stay silent between requests.
    pub idle_timeout: Duration,
    /// How long one frame to a client may take to send.
    pub write_timeout: Duration,
    /// How long a quiet subscription waits before a heartbeat.
    pub heartbeat: Duration,
    /// Deltas buffered per subscriber before it is resynced.
    pub queue_capacity: usize,
    /// How long [`ServerHandle::stop`] waits for subscription streams to
    /// deliver their last events.
    pub drain_timeout: Duration,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            server_name: format!("glint-ipc/{}", env!("CARGO_PKG_VERSION")),
            max_connections: 32,
            max_connections_per_client: 8,
            read_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(30),
            write_timeout: Duration::from_secs(5),
            heartbeat: Duration::from_secs(5),
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            drain_timeout: Duration::from_secs(2),
        }
    }
}

impl ServerOptions {
    /// Defaults with this server name.
    pub fn named(server_name: impl Into<String>) -> Self {
        Self {
            server_name: server_name.into(),
            ..Self::default()
        }
    }
}

#[derive(Default)]
struct Streams {
    active: Mutex<usize>,
    done: Condvar,
}

struct Shared {
    hub: Arc<Hub>,
    control: Arc<dyn Control>,
    options: ServerOptions,
    slots: Mutex<HashMap<ClientId, usize>>,
    counters: Counters,
    streams: Streams,
}

/// See [`ConnectionCounts`].
#[derive(Default)]
struct Counters {
    refused_busy: AtomicU64,
    refused_client_limit: AtomicU64,
    refused_user: AtomicU64,
    timed_out: AtomicU64,
}

fn count(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

impl Counters {
    fn read(&self) -> ConnectionCounts {
        ConnectionCounts {
            refused_busy: self.refused_busy.load(Ordering::Relaxed),
            refused_client_limit: self.refused_client_limit.load(Ordering::Relaxed),
            refused_user: self.refused_user.load(Ordering::Relaxed),
            timed_out: self.timed_out.load(Ordering::Relaxed),
        }
    }
}

/// A connection slot, given back when dropped.
struct Slot {
    shared: Arc<Shared>,
    client: ClientId,
}

impl Slot {
    /// Take a slot for `client`, or say why there is none.
    fn take(shared: &Arc<Shared>, client: ClientId) -> Result<Self, IpcError> {
        let options = &shared.options;
        let mut slots = shared.slots.lock().unwrap_or_else(PoisonError::into_inner);
        if slots.values().sum::<usize>() >= options.max_connections {
            count(&shared.counters.refused_busy);
            return Err(IpcError::new(
                ErrorCode::Busy,
                format!(
                    "the core is serving its maximum of {} connections",
                    options.max_connections
                ),
            ));
        }
        let held = slots.get(&client).copied().unwrap_or(0);
        if held >= options.max_connections_per_client {
            count(&shared.counters.refused_client_limit);
            return Err(IpcError::new(
                ErrorCode::Busy,
                format!("this client already holds its maximum of {held} connections"),
            ));
        }
        slots.insert(client, held + 1);
        Ok(Self {
            shared: Arc::clone(shared),
            client,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut slots = self
            .shared
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = slots.get_mut(&self.client) {
            *held -= 1;
            if *held == 0 {
                slots.remove(&self.client);
            }
        }
    }
}

/// A running server. [`stop`](Self::stop) (or dropping it) stops accepting,
/// lets subscription streams deliver their final events and removes the
/// endpoint record.
pub struct ServerHandle {
    endpoint: Endpoint,
    paths: GlintPaths,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for ServerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerHandle")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

/// Bind a fresh endpoint for `paths`, write the endpoint record and serve
/// `hub` until stopped.
///
/// # Errors
///
/// `GLINT_IPC_ENDPOINT_IN_USE` when the name is taken, or the transport or
/// record error.
pub fn serve(
    paths: &GlintPaths,
    hub: Arc<Hub>,
    control: Arc<dyn Control>,
    options: ServerOptions,
) -> Result<ServerHandle, IpcError> {
    let endpoint = Endpoint::generate(paths);
    let listener = endpoint.listen()?;
    endpoint.write_record(paths)?;
    let stop = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared {
        hub,
        control,
        options,
        slots: Mutex::default(),
        counters: Counters::default(),
        streams: Streams::default(),
    });
    let accept = {
        let stop = Arc::clone(&stop);
        let shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("glint-ipc-accept".into())
            .spawn(move || accept_loop(&listener, &stop, &shared))
            .map_err(|error| IpcError::from_io("spawn accept thread", &error))?
    };
    Ok(ServerHandle {
        endpoint,
        paths: paths.clone(),
        stop,
        accept: Some(accept),
        shared,
    })
}

impl ServerHandle {
    /// The endpoint being served.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Stop: no new connections, wait (bounded) for subscription streams
    /// to finish, remove the endpoint record. Close the hub first so the
    /// streams can end.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let deadline = Instant::now() + self.shared.options.drain_timeout;
        let streams = &self.shared.streams;
        let mut active = streams
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while *active > 0 {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            active = streams
                .done
                .wait_timeout(active, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(active);
        endpoint::remove_record(&self.paths, &self.endpoint);
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        if self.accept.is_some() {
            self.shutdown();
        }
    }
}

const ACCEPT_POLL: Duration = Duration::from_millis(20);

fn accept_loop(listener: &LocalSocketListener, stop: &AtomicBool, shared: &Arc<Shared>) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok(stream) => {
                // The listener accepts non-blockingly so the loop can poll
                // `stop`. On macOS and the BSDs an accepted socket inherits
                // that flag, so connection reads would fail with WouldBlock
                // and the client would see a broken pipe. Connections are
                // served blocking on every platform.
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let stream = Stream::new(stream);
                let slot = match Slot::take(shared, stream.client_id()) {
                    Ok(slot) => slot,
                    Err(error) => {
                        refuse(&stream, error);
                        continue;
                    }
                };
                // When no thread can be started the closure is dropped, and
                // the slot and the stream with it.
                let _ = thread::Builder::new()
                    .name("glint-ipc-conn".into())
                    .spawn(move || {
                        let slot = slot;
                        let stream = stream;
                        Connection::new(&stream, &slot.shared).run();
                    });
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            // A client that vanished between connect and accept, or a
            // transient OS error: keep serving.
            Err(_) => thread::sleep(ACCEPT_POLL),
        }
    }
}

/// How long the accept loop may spend on telling a client it is refused. The
/// message fits a new connection's empty buffer, so this is never reached.
const REFUSE_TIMEOUT: Duration = Duration::from_millis(100);

fn refuse(stream: &Stream, error: IpcError) {
    let frame = ServerFrame::Response(ResponseEnvelope::error(None, SUPPORTED_VERSIONS.max, error));
    if let Ok(bytes) = encode_frame(&frame, MAX_RESPONSE_BYTES) {
        let _ = codec::write_frame(&mut stream.writer(REFUSE_TIMEOUT), &bytes);
    }
}

struct Connection<'a> {
    stream: &'a Stream,
    shared: &'a Shared,
    api_version: Option<u32>,
}

enum Flow {
    Continue,
    Close,
}

impl<'a> Connection<'a> {
    fn new(stream: &'a Stream, shared: &'a Shared) -> Self {
        Self {
            stream,
            shared,
            api_version: None,
        }
    }

    fn version(&self) -> u32 {
        self.api_version.unwrap_or(SUPPORTED_VERSIONS.max)
    }

    /// Send a frame; `false` when the peer is gone.
    fn send(&mut self, frame: &ServerFrame) -> bool {
        let bytes = match encode_frame(frame, MAX_RESPONSE_BYTES) {
            Ok(bytes) => bytes,
            Err(error) => {
                // Never send a truncated or oversized frame: replace it with
                // a typed error that names the request.
                let request_id = match frame {
                    ServerFrame::Response(response) => response.request_id.clone(),
                    _ => None,
                };
                let fallback = ServerFrame::Response(ResponseEnvelope::error(
                    request_id,
                    self.version(),
                    error,
                ));
                match encode_frame(&fallback, MAX_RESPONSE_BYTES) {
                    Ok(bytes) => bytes,
                    Err(_) => return false,
                }
            }
        };
        let mut writer = self.stream.writer(self.shared.options.write_timeout);
        match codec::write_frame(&mut writer, &bytes) {
            Ok(()) => true,
            Err(error) => {
                // The peer stopped reading, so there is no telling it.
                if error.kind() == io::ErrorKind::TimedOut {
                    count(&self.shared.counters.timed_out);
                }
                false
            }
        }
    }

    fn send_error(&mut self, request_id: Option<String>, error: IpcError) -> bool {
        let frame =
            ServerFrame::Response(ResponseEnvelope::error(request_id, self.version(), error));
        self.send(&frame)
    }

    fn run(mut self) {
        loop {
            let options = &self.shared.options;
            // The handshake is one frame with one deadline: starting it late
            // buys no time.
            let (quiet, frame) = match self.api_version {
                Some(_) => (options.idle_timeout, Some(options.read_timeout)),
                None => (options.read_timeout, None),
            };
            let mut reader = self.stream.frame_reader(quiet, frame);
            let body = match read_frame(&mut reader, MAX_REQUEST_BYTES) {
                Ok(Some(body)) => body,
                Ok(None) => return,
                Err(codec::FrameError::Io(error)) if error.kind() == io::ErrorKind::TimedOut => {
                    count(&self.shared.counters.timed_out);
                    let message = if reader.started() {
                        format!(
                            "the rest of a frame did not arrive within {} ms",
                            options.read_timeout.as_millis()
                        )
                    } else {
                        format!("no request within {} ms", quiet.as_millis())
                    };
                    self.send_error(None, IpcError::new(ErrorCode::Timeout, message));
                    return;
                }
                Err(error) => {
                    // Oversized or empty frames get a typed answer; after
                    // a bad length the stream is out of sync, so close.
                    if matches!(
                        error,
                        codec::FrameError::TooLarge { .. } | codec::FrameError::Empty
                    ) {
                        self.send_error(None, error.to_ipc());
                    }
                    return;
                }
            };
            // Only the first frame of a connection arrives before the
            // handshake: every one that does not complete it closes.
            if self.api_version.is_none()
                && let Err(error) = self.stream.verify_client()
            {
                count(&self.shared.counters.refused_user);
                self.send_error(None, error);
                return;
            }
            if let Flow::Close = self.handle(&body) {
                return;
            }
        }
    }

    fn handle(&mut self, body: &[u8]) -> Flow {
        let frame = match decode_client_frame(body) {
            Ok(frame) => frame,
            Err(decode) => {
                // The length prefix kept the stream in sync: answer and
                // keep the connection, except before the handshake.
                let close = self.api_version.is_none();
                let sent = self.send_error(decode.request_id, decode.error);
                return if sent && !close {
                    Flow::Continue
                } else {
                    Flow::Close
                };
            }
        };
        match frame {
            ClientFrame::Hello(hello) => {
                if self.api_version.is_some() {
                    let error = IpcError::new(ErrorCode::ProtocolViolation, "second hello");
                    return Self::flow(self.send_error(None, error));
                }
                match SUPPORTED_VERSIONS.negotiate(hello.versions) {
                    Some(version) => {
                        self.api_version = Some(version);
                        let welcome = ServerFrame::Welcome(Welcome::new(
                            version,
                            self.shared.options.server_name.clone(),
                        ));
                        Self::flow(self.send(&welcome))
                    }
                    None => {
                        let error = IpcError::new(
                            ErrorCode::VersionUnsupported,
                            format!(
                                "client speaks API {}..={}, server speaks {}..={}",
                                hello.versions.min,
                                hello.versions.max,
                                SUPPORTED_VERSIONS.min,
                                SUPPORTED_VERSIONS.max
                            ),
                        );
                        self.send_error(None, error);
                        Flow::Close
                    }
                }
            }
            ClientFrame::Request(envelope) => {
                let Some(version) = self.api_version else {
                    let error = IpcError::new(
                        ErrorCode::HandshakeRequired,
                        "send hello before any request",
                    );
                    self.send_error(Some(envelope.request_id), error);
                    return Flow::Close;
                };
                if envelope.api_version != version {
                    let error = IpcError::new(
                        ErrorCode::VersionUnsupported,
                        format!(
                            "request carries API {}, the connection negotiated {version}",
                            envelope.api_version
                        ),
                    );
                    return Self::flow(self.send_error(Some(envelope.request_id), error));
                }
                if envelope.request == GlintRequest::Subscribe {
                    self.stream_subscription(envelope.request_id);
                    return Flow::Close;
                }
                let result = match self.answer(&envelope.request) {
                    Ok(body) => Outcome::Ok(body),
                    Err(error) => Outcome::Error(error),
                };
                let frame = ServerFrame::Response(ResponseEnvelope {
                    request_id: Some(envelope.request_id),
                    api_version: version,
                    result,
                });
                Self::flow(self.send(&frame))
            }
            ClientFrame::Goodbye => Flow::Close,
        }
    }

    fn flow(sent: bool) -> Flow {
        if sent { Flow::Continue } else { Flow::Close }
    }

    fn answer(&self, request: &GlintRequest) -> Result<ResponseBody, IpcError> {
        let hub = &self.shared.hub;
        let (sequence, snapshot) = hub.snapshot();
        let not_ready = |what: &str| {
            IpcError::new(
                ErrorCode::NotReady,
                format!("{what} is not known yet (lifecycle {})", snapshot.lifecycle),
            )
        };
        match request {
            GlintRequest::Ping => Ok(ResponseBody::Pong),
            GlintRequest::GetStatus => Ok(ResponseBody::Status(StatusReply {
                lifecycle: snapshot.lifecycle.clone(),
                daemon: snapshot.daemon.clone(),
                pid: snapshot.pid,
                sequence,
                connections: Some(self.shared.counters.read()),
            })),
            GlintRequest::GetSnapshot => Ok(ResponseBody::Snapshot(Box::new(SnapshotReply::new(
                sequence,
                snapshot.clone(),
            )))),
            GlintRequest::GetState => snapshot
                .state
                .clone()
                .map(ResponseBody::State)
                .ok_or_else(|| not_ready("state")),
            GlintRequest::GetConfig => snapshot
                .config
                .clone()
                .map(ResponseBody::Config)
                .ok_or_else(|| not_ready("config")),
            GlintRequest::GetCapabilities => snapshot
                .capabilities
                .clone()
                .map(ResponseBody::Capabilities)
                .ok_or_else(|| not_ready("capabilities")),
            GlintRequest::GetTheme => snapshot
                .theme
                .clone()
                .map(|theme| ResponseBody::Theme(Box::new(theme)))
                .ok_or_else(|| not_ready("theme")),
            GlintRequest::Shutdown => self
                .shared
                .control
                .shutdown()
                .map(|initiated| ResponseBody::ShutdownAccepted(ShutdownReply { initiated })),
            GlintRequest::Subscribe => Err(IpcError::new(
                ErrorCode::Internal,
                "subscribe is handled by the stream",
            )),
            operation if operation.is_operation() => {
                if snapshot.shutdown_reason.is_some() {
                    return Err(IpcError::new(
                        ErrorCode::ShuttingDown,
                        "the core is shutting down; nothing was changed",
                    ));
                }
                self.shared.control.operate(operation)
            }
            other => Err(IpcError::new(
                ErrorCode::UnknownRequest,
                format!("unknown request type {:?}", other.type_name()),
            )),
        }
    }

    fn stream_subscription(&mut self, request_id: String) {
        let version = self.version();
        let Some((subscriber, sequence, snapshot)) = self
            .shared
            .hub
            .subscribe(self.shared.options.queue_capacity)
        else {
            let reason = self.shared.hub.closed().unwrap_or_default();
            let error = IpcError::new(
                ErrorCode::ShuttingDown,
                format!("the core is shutting down: {reason}"),
            );
            self.send_error(Some(request_id), error);
            return;
        };
        let _guard = StreamGuard::enter(&self.shared.streams);
        let frame = ServerFrame::Response(ResponseEnvelope::ok(
            request_id,
            version,
            ResponseBody::Subscribed(Box::new(SnapshotReply::new(sequence, snapshot))),
        ));
        if !self.send(&frame) {
            return;
        }
        self.pump(&subscriber, sequence);
    }

    fn pump(&mut self, subscriber: &Subscriber, mut last: u64) {
        loop {
            let event = match subscriber.next(self.shared.options.heartbeat) {
                Next::Delta(sequence, delta) => {
                    last = sequence;
                    StreamEvent::Delta { sequence, delta }
                }
                Next::Lagged => {
                    let (sequence, snapshot) = self.shared.hub.resync(subscriber);
                    last = sequence;
                    StreamEvent::Snapshot {
                        sequence,
                        reason: "lagged".to_owned(),
                        snapshot: Box::new(snapshot),
                    }
                }
                Next::Idle => StreamEvent::Heartbeat { sequence: last },
                Next::Closed(reason) => {
                    let _ = self.send(&ServerFrame::Event {
                        event: StreamEvent::Closed {
                            sequence: last,
                            reason,
                        },
                    });
                    return;
                }
            };
            if !self.send(&ServerFrame::Event { event }) {
                return;
            }
        }
    }
}

struct StreamGuard<'a>(&'a Streams);

impl<'a> StreamGuard<'a> {
    fn enter(streams: &'a Streams) -> Self {
        *streams
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += 1;
        Self(streams)
    }
}

impl Drop for StreamGuard<'_> {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap_or_else(PoisonError::into_inner);
        *active -= 1;
        self.0.done.notify_all();
    }
}
