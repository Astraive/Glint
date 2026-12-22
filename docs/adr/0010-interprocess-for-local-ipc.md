# ADR 0010: `interprocess` for the local IPC transport, with a versioned JSON envelope

- **Status:** Accepted
- **Date:** 2026-11-24
- **Ticket:** COR-003; amended 2026-12-22 by COR-009 and SEC-002
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** RECOMMENDED ("Candidate transport: Unix domain sockets for Linux/macOS and named pipes or equivalent local IPC for Windows"; the illustrative `GlintRequest` / `ResponseEnvelope` contract)
- **Plan sections affected:** [IPC design](../plan/02-architecture/process-model-and-ipc.md#ipc-design), [Protocol evolution](../plan/02-architecture/process-model-and-ipc.md#protocol-evolution), [Event model](../plan/02-architecture/process-model-and-ipc.md#event-model)

## Context

The manager, the CLI and, after the process split (COR-007), the shell
need to talk to the per-user core. The plan proposes Unix domain sockets on
Linux and macOS, named pipes on Windows, typed and explicitly versioned
messages, bounded and timeout-aware responses, distinct permission-denied,
unsupported and failure results, no arbitrary command names, and events
with sequence IDs and snapshots so clients recover after reconnect.

Core crates may not depend on OS-binding crates (`windows*`, `libc` is
portable; [module boundaries](../architecture/module-boundaries.md) rule
R3). Picking a dependency and fixing IPC command names are ADR-level
changes (see the [ADR README](README.md)).

Candidates:

- `interprocess` 2.4 (`0BSD OR Apache-2.0`): one `local_socket` API over
  Windows named pipes and Unix domain sockets, synchronous and Tokio
  flavours. On Windows it creates pipes overlapped (concurrent read and
  write on one connection work), with `FILE_FLAG_FIRST_PIPE_INSTANCE` on
  the first instance and `PIPE_REJECT_REMOTE_CLIENTS` by default, and takes
  a security descriptor (parsed from SDDL); on Unix it takes the socket
  file mode. Dependencies: `windows-sys` 0.61 (already locked), `recvmsg`,
  `widestring` and `doctest-file` on Windows, `libc` on Unix. No async
  runtime unless the `tokio` feature is enabled.
- `parity-tokio-ipc` and similar: Tokio only; Glint's core is synchronous
  threads today, and pulling in a runtime for one transport is not
  justified yet.
- Hand-written transports: `std::os::unix::net` covers Unix, but Windows
  named pipes would need `windows-sys` calls in a core crate (rule R3) or a
  new adapter crate before any native host exists.

## Decision

1. **Transport.** `crates/glint-ipc` depends on `interprocess` (`2.4.9`,
   default features off, synchronous API). The endpoint is a named pipe
   `\\.\pipe\glint-ipc-<16 hex>` on Windows and `<data>/ipc.sock` on Unix.
   The pipe suffix is random per server start, and the server writes the
   endpoint into `<data>/ipc.endpoint` (write and rename) for clients;
   clients accept only names Glint itself would create.
2. **Access restriction (COR-003, completed by SEC-002).** The OS refuses
   other users first. Windows: the pipe is owned by the user running the
   core and has a protected DACL with one entry, for that user's SID, plus a
   medium integrity label that refuses reads and writes from below
   (`O:<sid>D:P(A;;GA;;;<sid>)S:(ML;;NWNR;;;ME)`: no other user, anonymous,
   AppContainer or low-integrity access), first-instance creation, remote
   clients rejected. Unix: socket mode `0600` inside the `0700` data root.
   Then each side checks the other. The server compares the client's user
   with its own once the first frame is read and before acting on it: the
   token Windows recorded for the pipe client (impersonation, never a
   process ID, which can be reused), or the socket's peer credentials. This
   is what stops root on Unix. A mismatch, or a user that cannot be told, is
   `GLINT_IPC_PERMISSION_DENIED`. The client compares the pipe's owner, or
   the listening socket's credentials, before it sends anything.
3. **Framing.** A 4-byte big-endian length, then UTF-8 JSON. Requests are
   limited to 64 KiB and responses to 1 MiB; the length is checked before
   the body is read, an oversized or empty frame is refused with a typed
   error and the connection is closed.
4. **Envelope, API version 1.** The client sends
   `{"kind":"hello","versions":{"min","max"},"client"}`; the server answers
   `welcome` with the newest common `api_version` or
   `GLINT_IPC_VERSION_UNSUPPORTED` and closes. Each request is
   `{"kind":"request","request_id","api_version","request":{"type","payload"?}}`
   and gets exactly one `response` with the same `request_id` and
   `result: {"ok": {...}}` or `result: {"error": {code, category, message}}`.
   Request types are a closed, kebab-case set: `ping`, `get-status`,
   `get-snapshot`, `get-state`, `get-config`, `get-capabilities`,
   `get-theme`, `subscribe`, `shutdown`. Anything else is
   `GLINT_IPC_UNKNOWN_REQUEST`; there is no generic command, path-taking
   execution or shell request. Error codes are `GLINT_IPC_*` with the
   categories `unsupported`, `permission-denied`, `unavailable`, `timeout`
   and `failure`. Golden fixtures live in `crates/glint-ipc/tests/fixtures/`.
5. **Subscriptions.** `subscribe` answers with the current snapshot and its
   sequence number; the connection then carries only `event` frames:
   `delta` (always `sequence + 1`), `heartbeat` (the last sequence),
   `snapshot` (a resync after the server dropped deltas for a lagging
   subscriber with a bounded queue) and `closed`. A client that sees a gap,
   or reconnects, subscribes again and gets the current snapshot; it never
   depends on deltas it missed.
6. **Evolution.** Additive changes (new request types, response fields,
   delta types) keep version 1 when old clients can ignore them; anything
   else bumps `api_version`, and servers keep answering the older versions
   they list in `supported`.

7. **Deadlines and limits (COR-009).** The server gives a client 5 s from
   the connection to complete its handshake and 5 s for the rest of any later
   frame it has started (one deadline for the whole frame, so single bytes do
   not extend it),
   30 s of silence between requests, and 5 s to take a frame the server
   sends. Time the host spends on a request does not count, and a
   subscription has no idle deadline because heartbeats show whether it is
   read. A client that runs out of time gets `GLINT_IPC_TIMEOUT` where it can
   still be told and is disconnected. Of the 32 connections one client
   process gets at most 8; the next is refused with `GLINT_IPC_BUSY`. The
   process is the one the OS reports for the connection (`SO_PEERCRED`,
   `LOCAL_PEERPID` on macOS, `GetNamedPipeClientProcessId`), never one the
   client names; connections without one share a single allowance.
   `get-status` carries counts of refused and timed-out connections
   (`connections`, an optional field, so version 1 stays), which
   `glint status` and `glint doctor` show. No request content is logged or
   counted.
8. **Closing (COR-009).** Dropping a connection closes it at once. On Windows
   `interprocess` would instead queue the pipe for a single background
   thread that waits, without a limit, until the peer has read everything;
   one peer that never reads then keeps every later connection of the process
   open. Written bytes stay readable after a close, so nothing is lost.

## Consequences

- `glint-ipc` depends on `windows-sys` directly, as the one reviewed
  exception to rule R3 (`ALLOW` in
  [`check-crate-boundaries.py`](../../scripts/check-crate-boundaries.py)).
  `interprocess` offers neither pipe reads and writes with a deadline nor the
  user at the other end. All of it, and all unsafe code of the crate, is in
  `src/windows.rs`; the rest of the crate denies unsafe code. On Unix the
  crate uses `nix` for the process's own user and, on macOS, the client's
  process ID. Both were in the lock file already.
- Reads are served from a published snapshot (`Hub`), never from the
  daemon's handles, so the daemon stays the only writer.
- Inventory additions: `interprocess` (0BSD OR Apache-2.0, used under
  Apache-2.0) and `widestring` (MIT OR Apache-2.0) pass the allow-list.
  `recvmsg` and `doctest-file` are `0BSD` only, which the Rust allow-list
  does not name; they get per-crate `[[licenses.exceptions]]` entries in
  [deny.toml](../../deny.toml), recorded in the
  [license policy](../legal/license-policy.md#exceptions) and pending
  maintainer approval. 0BSD has no conditions at all.
- Clients get per-request deadlines from a reader thread. A client that
  keeps a connection without using it must expect `GLINT_IPC_TIMEOUT` after
  30 s and reconnect; the CLI and the manager open one per use.
- A subscriber that takes longer than 5 s to read a frame is disconnected
  instead of resynced and subscribes again.
- The limit per client is per process, not per user: several processes of the
  same user can still fill the pool together. A same-user process is trusted
  as much as the user (threat model, non-goals).
- The pipe belongs to the user even when the core runs elevated, which is
  still not supported. Hosted Windows runners are elevated, so CI also serves
  a client as a new standard account, without `SeImpersonatePrivilege`.
  Clients and cores of the same user at different elevation have not been
  tested.

## Alternatives considered

- Tokio-based IPC crates: rejected for now (no async runtime in the core).
- A new `glint-windows` crate holding raw named pipe code: SEC-002 needs
  token checks that `interprocess` cannot provide, but a core crate may not
  depend on an adapter (R2), so every host and client would have to inject
  them, and one that forgot would run unprotected. One small module in the
  crate that owns the endpoint keeps the checks unconditional.
- Non-blocking pipes polled for data, to get deadlines without `windows-sys`:
  `interprocess` reports an empty non-blocking pipe as end of stream, and
  polling costs latency and wake-ups.
- The `tokio` flavour of `interprocess` for its cancellable reads: an async
  runtime in the core for one deadline.
- Length-delimited binary (CBOR, bincode): JSON keeps golden fixtures
  readable and matches the CLI's JSON output; the 1 MiB bound keeps cost
  predictable.

## Migration notes

None: no IPC existed before. The CLI does not use the transport yet
(CLI-006).
