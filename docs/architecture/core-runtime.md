# Core runtime: one process, separate crates

Status: **implemented for the headless MVP** (COR-001, COR-002, COR-003, CLI-006). This page records how
the core process is put together, what the combined process costs in trust,
and when it must be split. It follows [ADR 0001](../adr/0001-single-process-mvp-with-separate-crates.md)
and the plan's [process table](../plan/02-architecture/system-architecture.md#processes-recommended);
the plan's multi-process design stays the target (COR-007).

## Crates and the binary

| Piece | Role | Depends on |
|---|---|---|
| `crates/glint-daemon` | State authority: the only holder of the `Installer`, and with it the only read-write handle to the state database and the package store. Opens state with startup recovery, resolves config, discovers capabilities, selects the theme | storage, installer, schema, platform, surfaces |
| `crates/glint-shell` | Surface presentation: opens the selected surfaces through a `SurfaceBackend`, closes them and releases work-area reservations | surfaces only |
| `crates/glint-core` | Lifecycle and orchestration: `Runtime` drives both services through their traits, emits typed events, owns shutdown; `CoreIpc` publishes its state over local IPC | daemon, shell, storage (paths), ipc |
| `crates/glint-ipc` | Local IPC (COR-003, [ADR 0010](../adr/0010-interprocess-for-local-ipc.md)): versioned envelope, snapshot hub, server, client, named pipe / Unix socket endpoint | storage (paths), `interprocess` |
| `apps/daemon` (binary `glint-daemon`) | Thin host: arguments, stdin control channel, IPC wiring, exit codes | core |

`glint-daemon` and `glint-shell` do not depend on each other or on
`glint-core`, so the graph has no cycle (Cargo would refuse one, and
`daemon_and_shell_crates_have_no_dependency_on_each_other` in
`crates/glint-core/tests/lifecycle.rs` pins it). The shell has no storage or
installer dependency at all (`the_shell_cannot_reach_profile_or_package_state`).

## Service contracts

`DaemonService` (one call per boot stage, `plan_apply` and `apply`, plus
`status` and `shutdown`) and `ShellService` (`present`, `stage`, `promote`,
`discard`, `status`, `close_all`) take and return owned data: `GlintPaths`, reports, a `ThemeSelection`, a `PresentRequest`. No
database connection, file handle or installer reference ever crosses them.
In the MVP the runtime holds the implementations directly. After the split
an IPC client implements each trait and the runtime is unchanged: the
transport changes, the semantics do not. Errors keep their stable codes
across the contract (`GLINT_DAEMON_*`, `GLINT_SHELL_*`, and the wrapped
`GLINT_INSTALL_*` or `GLINT_STORAGE_*` code in `CoreError::source_code`).

## Boot sequence

`Runtime::start` walks these stages in order. Each emits a
`LifecycleEvent::StateChanged` into `starting:<stage>` and a
`StageCompleted` summary:

1. `resolve-paths`: `GlintPaths` from `GLINT_HOME` or the OS; Glint's
   directories created (ADR 0007).
2. `acquire-instance`: the per-user single-instance lock (see
   [single instance](#single-instance)), before anything opens the
   database.
3. `open-state`: the daemon opens the database (migrating, or quarantining a
   corrupt one), takes the installer lock and runs `recover_pending`. Installed
   themes and the active theme come back after a quarantine. Pins live only in
   the database, so the warning says that nothing is pinned any more.
4. `resolve-config`: bundled defaults plus the user `config.toml`. A
   rejected user config is a warning and the defaults apply.
5. `discover-capabilities`: through the `CapabilityAdapter` that
   `glint-daemon` selected for this session ([below](#platform-adapter-cap-007)).
   No adapter has a provider yet, so nothing is usable and every surface is
   skipped with its reason. A failed discovery is a warning and every
   capability is unusable (fail closed).
6. `select-theme`: the active profile through its lock (COR-005, COR-011).
   Every release it names is verified against its content address and passed
   through the capability gate (`evaluate_manifest`) before the shell hears
   of it; then the composition resolver picks each surface
   ([profile format](profile-format.md#files-activation-and-boot)). An
   unusable override falls back to the base theme for its surface. An
   unusable base theme selects the bundled default theme
   (`themes/default/glint.json`, embedded in the binary) with a typed
   `FallbackReason`: `no-active-theme`, `not-installed`,
   `manifest-unusable`, `capability-refused`, `integrity-failed`,
   `package-unreadable`, `lock-drift` or `profile-unusable`. With
   `shell.use_default_fallback = false` the boot fails with
   `GLINT_DAEMON_FALLBACK_DISABLED` instead of presenting anything.
   Surfaces whose required capability is unusable are left out and listed.
7. `start-shell`: the shell presents the remaining surfaces. A surface the
   backend cannot open is a warning; the rest still open.

Degraded outcomes are `LifecycleEvent::Warning`s with stable
`GLINT_CORE_WARN_*` codes (recovered database, recovery work, journalled
apply, incomplete rollback, rejected config, config diagnostics, capabilities unavailable, theme
fallback, profile finding, profile resolution, lock migration offered, lock
repinned, activation files, applied partially, surface skipped, surface failed). A failed stage closes the shell
and the daemon, sets `failed:<stage>` and returns a `CoreError` with the
stage, a category (unsupported, permission-denied, unavailable, timeout,
failure) and the component's own code. An interrupted apply found at
startup is rolled back when every preference it may have changed has its
native adapter registered. A preference that could not be put back is named in
`GLINT_CORE_WARN_ROLLBACK_INCOMPLETE`. Without the adapters the apply stays
journalled, `GLINT_CORE_WARN_PENDING_APPLY` names what may have been changed
and offers the recovery, and every other apply but safe mode is refused with
`GLINT_APPLY_RECOVERY_REQUIRED` until the user accepts it with `glint recover`
(the `recover-apply` request). Accepting it restores what it can, reports the
rest as `GLINT_APPLY_ROLLBACK_INCOMPLETE` and ends the interrupted apply either
way.

The runtime never modifies the OS shell. Only a native `SurfaceBackend`
could, and the headless backend used today opens no window and reserves no
work area.

## Applying a profile

`Runtime::apply_profile` (COR-006) moves the desktop to another profile as
one transaction. A client's `theme-use` and `safe-mode` take the same path.

1. **Desired state.** `DaemonService::plan_apply` verifies the installed
   releases, resolves the profile, checks hard capabilities (the manifests'
   `requiredCapabilities`) and compares every requested native preference
   with its current value. A missing hard capability stops here with
   `GLINT_DAEMON_THEME_INCOMPATIBLE`; nothing has changed.
2. **Approval.** When a native preference would change, the caller's
   `approve` callback sees the current and the wanted value and whether it
   can be restored. Without approval: `GLINT_DAEMON_NATIVE_NOT_APPROVED`.
   IPC clients cannot ask for native changes yet.
3. **Snapshot and journal** (`Installer::apply`, INS-005).
4. **Surfaces.** `ShellService::stage` opens the new surfaces beside the
   current ones. A current panel only gives up its work-area reservation
   while the new one takes it.
5. **Native changes**, one by one.
6. **Commit** the activation with its `profile.json` and `profile.lock`, then
   `promote`: the old surfaces close. From here the change stands: a file
   that cannot be written, or a `profile.json` kept aside, is a warning
   (`GLINT_CORE_WARN_ACTIVATION_FILES`, `warnings` in the reply to the
   client), not a failure.

What the approved plan says is what is committed. An edit of `profile.json`
made while the question is open is kept aside.

A failure in 4 to 6, up to the commit itself, discards the new surfaces, shows the old ones as before
and restores the preferences in reverse order
(`GLINT_DAEMON_APPLY_FAILED`, wrapping the `GLINT_APPLY_*` code and the
rollback report, whose `restored` and `notRestored` settings IPC clients get
too). When Glint's own state could not be written, the error is the storage
error, or `GLINT_APPLY_ROLLBACK_INCOMPLETE` when a preference could not be
restored either. A crash leaves the old profile active and the journal for
the next boot.

`ApplyRequest::allow_partial` is the explicit partial mode: missing hard
capabilities and surfaces that cannot open are tolerated, reported and fall
back. Safe mode uses it. No native preference adapter exists yet, so the
native steps are proven with in-memory adapters
(`crates/glint-core/tests/profile_apply.rs`), and surfaces with the headless
backend.

## Shutdown

`Runtime::shutdown` (or dropping a ready runtime) runs `close-shell` (every
surface in reverse order, every work-area reservation released),
`flush-state` (the active-theme record mirrored, the database closed, the
installer lock released) and `release-instance` (owner record removed, then
the instance lock released, so a new instance can only start once state is
closed). Every step runs even when an earlier one failed; failures are
listed in `ShutdownReport::errors`. A failed boot releases the same
resources. All state writes already commit with `synchronous = FULL`, so
there is no buffered state to lose.

Shutdown triggers converge on a `ShutdownSignal` (first reason wins), and
`Runtime::run_until` waits on it. The `glint-daemon` binary fires it when
stdin carries `shutdown` (`requested`) or closes (`control-channel-closed`).
The system's requests to stop (COR-010) are `session-ending`:

| System | Request | Where |
|---|---|---|
| Windows | Ctrl+C, Ctrl+Break, the console window closing, `WM_ENDSESSION` at logoff, restart and shutdown, `WM_CLOSE` from `taskkill` | `glint_windows::watch_session_end`, with a hidden window of its own |
| Linux, macOS | SIGTERM, SIGINT, SIGHUP | `watch_session_end` of `glint-linux` and `glint-macos` |

They come from other threads and as often as the system likes; `StopRequests`
makes one clean shutdown of them. Where the process ends as soon as the system has
its answer, the answer waits for the core. When the core is not done 4.5 seconds
after the first request, the reserved screen edges are given back and the process
ends with code 1. A process that is killed gives nothing back itself. That is safe
for state (the OS releases both file locks, every write is an already-committed
transaction, startup recovery handles the rest;
`a_killed_instance_leaves_no_stale_lock_and_a_healthy_database`), and Windows
removes its windows with their edges (threat-model row B9.1).

`cargo test -p glint-core --test stop_requests` covers the order and the limit,
`cargo test -p glint-linux --test shutdown_signals` (and `-p glint-macos`) the
signals, and `apps/daemon/e2e/windows-surfaces.ps1` each request to the real
process on Windows. Neither Linux nor macOS has been tried on real hardware.

## Single instance

Only one core runs per user, or more exactly per data root (a `GLINT_HOME`
root is its own instance). `InstanceLock::acquire` opens
`<data>/instance.lock` and takes an exclusive `File::try_lock`, the same
mechanism as the installer lock (`LockFileEx` on Windows, `flock`
elsewhere). The OS drops the lock when the process exits for any reason,
so a crash never leaves a stale lock. The holder then writes
`<data>/instance.owner` (`glint-instance 1`, `pid`, `started_at`) by
write-and-rename; it is a separate file because Windows blocks reads of a
locked range.

A second launch fails `acquire-instance` with `GLINT_CORE_ALREADY_RUNNING`
(category unavailable) carrying the owner record, before the database or
the installer lock is touched; the binary prints `already-running
pid=<pid> ipc=<state>` and exits with code 9. `probe_instance` answers "is
a core running?" without taking the lock, for clients such as the CLI. As
the plan asks, the second launch connects to the running instance: it
sends `get-status` over local IPC (`probe_ipc`) and prints the running
core's lifecycle state, or `unreachable` when the endpoint does not answer
(for example while the first instance is still booting). It does not
forward a request; the CLI does (CLI-006, see the Local IPC section below). A stale
owner record left by a crash is replaced by the next holder.

## Local IPC

Once `Runtime::start` returns, the host serves the core over local IPC
(COR-003, [ADR 0010](../adr/0010-interprocess-for-local-ipc.md)); the
`glint-daemon` binary prints `ipc listening <endpoint>`.

- **Endpoint.** A named pipe `\\.\pipe\glint-ipc-<16 hex>` on Windows (a
  random suffix per start, so the name cannot be predicted and squatted)
  or `<data>/ipc.sock` on Unix, through the portable `interprocess` crate.
  The server records it in `<data>/ipc.endpoint` after binding and removes
  the record when it stops; clients read the record and refuse names Glint
  would not create.
- **Who may connect (SEC-002).** Only the user running the core. Windows:
  the pipe is owned by that user, its protected DACL names only them, a
  medium integrity label keeps out sandboxed processes such as webview
  renderers, and `FILE_FLAG_FIRST_PIPE_INSTANCE` and
  `PIPE_REJECT_REMOTE_CLIENTS` are set. Unix: socket mode `0600` in the
  `0700` data root. On top of that the server refuses a client that acts as
  another user (root on Unix, for example) with
  `GLINT_IPC_PERMISSION_DENIED`, and a client sends nothing to an endpoint
  another user serves.
- **Protocol (API version 1).** Length-prefixed JSON frames (requests up to
  64 KiB, responses up to 1 MiB, checked before the body is read), a
  `hello`/`welcome` version negotiation, then request envelopes with a
  `request_id` and `api_version` and exactly one response each: a typed
  body or a typed error with a stable `GLINT_IPC_*` code and a category
  (unsupported, permission-denied, unavailable, timeout, failure). The
  requests are a closed set: `ping`, `get-status`, `get-snapshot`,
  `get-state`, `get-config`, `get-capabilities`, `get-theme`, `subscribe`,
  `shutdown`, and the typed theme operations `theme-list`, `theme-import`,
  `theme-use`, `theme-remove`, `theme-export`, `safe-mode` (CLI-006),
  `recover-apply` (INS-005), `theme-review` (MGR-004), `theme-pin`
  (INS-009), `profile-list`, `profile-create`, `profile-set-surface` and
  `profile-use` (PRF-004), `profile-inspect` and `profile-save` (MGR-007),
  `profile-export` (PRF-006), `theme-revert`, `permission-list` and
  `permission-revoke` (CLI-004), and `theme-update` (INS-008). Those were added to version 1 as new request
  types, which ADR 0010's evolution rule allows; a core without them answers
  `GLINT_IPC_UNKNOWN_REQUEST`, one that does not perform operations
  `GLINT_IPC_OPERATION_UNSUPPORTED`. Anything else is
  `GLINT_IPC_UNKNOWN_REQUEST`. Golden fixtures:
  `crates/glint-ipc/tests/fixtures/`.
- **Single writer kept.** `CoreIpc` feeds a `Hub` from the runtime's
  observer (lifecycle changes, warnings, shutdown steps) and from the boot
  reports (`publish_ready`). Reads are answered from that published
  snapshot; no read reaches the daemon's database or installer.
  `shutdown` fires the same `ShutdownSignal` as the stdin `shutdown` line.
- **Theme operations go through the single writer (CLI-006).** The server
  hands each operation to the host's `Control::operate`. `CoreIpc` queues it
  through an `operation_channel` to the runtime's own thread, where
  `Runtime::run_serving` (which replaces `run_until` in the binary) calls
  `Runtime::perform`: the daemon runs it on the installer it alone holds
  (`DaemonService::theme_operation`, embedding the bundled default theme
  archive like the CLI), and after a state change the runtime selects the
  theme again and re-presents the shell when the selection changed
  (`GLINT_CORE_WARN_RESELECT_FAILED` if it cannot). `theme-use` and
  `safe-mode` are [one apply transaction](#applying-a-profile) with the
  shell instead. Operations run one at a
  time; the control waits at most 60 s (`GLINT_IPC_TIMEOUT`), and operations
  still queued at shutdown are refused. Before answering, the control
  publishes `state` (installed count) and `theme` deltas, so a second client
  that reads after the answer, or is subscribed, sees the change. A failed
  operation is `GLINT_IPC_OPERATION_FAILED` with an `operation` object
  carrying the component's code (`GLINT_INSTALL_*`, `GLINT_SOURCE_*`,
  `GLINT_PACKAGE_*`, ...), a kind (`not-found`, `invalid-request`,
  `invalid-package`, `permission-denied`, `unsupported`, `failure`), the code
  chain and, for an installer failure, its `taxonomy` class (INS-006); it never
  becomes a success body. The theme summary and warnings carry the class as an
  optional `failure`. Paths in `theme-import` and
  `theme-export` must be absolute; nothing is executed. The CLI routes
  through this whenever a core runs ([CLI reference](../cli/reference.md#routing-through-the-core-cli-006)),
  so it never contends for the installer lock with the core.
- **Subscriptions.** `subscribe` returns the snapshot and its sequence
  number, then the connection streams deltas (`sequence + 1` each),
  heartbeats, a resync snapshot when the subscriber's bounded queue
  overflowed, and `closed` after the shutdown deltas. The client library
  refuses a gap (`GLINT_IPC_SEQUENCE_GAP`) and `reconnect` subscribes again
  for the current snapshot, so a client never depends on deltas it missed.
- **Bounds and timeouts.** At most 32 connections, 8 of them from one client
  process (the next gets `GLINT_IPC_BUSY`); 256 queued deltas per
  subscriber; client requests time out (5 s by default) and a timed-out
  connection is not reused. The server drops a client that takes more than
  5 s for its handshake, for the rest of a frame it has started or to read
  one, or that is silent for 30 s between requests, with
  `GLINT_IPC_TIMEOUT` where it can still be told (COR-009). `get-status`
  counts refused and timed-out connections, without who or what was
  involved; `glint status` and `glint doctor` show the counts.
- **Failure.** If the endpoint cannot be served the binary shuts the
  runtime down and exits 1 (`GLINT_CORE_IPC_FAILED` with the
  `GLINT_IPC_*` source code): a core nobody can reach is not reported as
  running.

Tests: `crates/glint-ipc/tests/` (codec, golden fixtures, the real
transport in process, deadlines and slot limits, and access control, for
which CI uses a second OS account on each hosted runner), `crates/glint-core/tests/ipc.rs` (also operations
on the runtime thread seen by a second client),
`crates/glint-daemon/tests/daemon.rs` (operations on the daemon's
installer), `apps/daemon/tests/ipc.rs` (the real binary: requests, a
subscription snapshot followed by ordered shutdown deltas, reconnect, an
unknown request refused, the second launch) and
`apps/cli/tests/ipc_client.rs` (the CLI against the real binary).

## Platform adapter (CAP-007)

`glint_platform::PlatformRegistry` holds one factory per adapter crate.
`select(&PlatformSession)` returns the `Arc<dyn PlatformAdapter>` of the first
that takes the session, which is the operating system plus eleven desktop
environment variables.

| Session | Adapter | What it can say today |
|---|---|---|
| Windows | `windows` | asks Windows for nine families; five have a [provider](native-providers.md) |
| Linux | `linux-hyprland`, `-sway`, `-niri`, `-kde`, `-gnome`, `-x11`, `-wayland` or `linux` | what its [services and settings](native-providers.md) offer, and which window mechanisms the desktop lacks; GNOME and X11 have no layer shell |
| macOS | `macos` | what its [providers](native-providers.md) and permissions allow |
| anything else | `unsupported` | that Glint has no adapter there, for every capability |

The variables identify a desktop; they do not prove that something works. A
capability without a provider is never reported usable.

While it serves, the core asks the adapter again every 15 s
(`CAPABILITY_REFRESH`), on the thread that runs operations. A change selects the
theme again, closes or opens the surfaces it affects and publishes a
`capabilities` delta, and a `theme` delta when the selection changed. The
adapters have no change events yet, so a pulled monitor can take up to 15 s to be
noticed. The manager's Integrations page puts each state into words;
`glint doctor` counts them.

`cargo test -p glint-tests --test platform_capabilities` runs the session matrix,
a monitor that is unplugged and a permission that is denied, on mocks.

## Starting at sign-in and leaving (COR-008)

The installed core is built with the feature `packaged`. At each start it makes
one entry of the user follow `app.startup`: `user-session`, the default, has the
desktop start this program at the next sign-in, `manual` removes the entry. It is
a `Run` value on Windows, an XDG autostart entry on Linux and a launch agent on
macOS, behind `glint_platform::LoginItem`; no service, no elevation. An entry
that the user switched off in the desktop's settings stays off, a rejected
`config.toml` changes nothing, and a core with `GLINT_HOME` has no entry. Such a
core is nobody's child: closing its stdin does not stop it, and it has no console
window.

| Argument | What it does |
|---|---|
| `--stop` | asks the running core to stop and waits until it has, at most 15 s; it never ends one by force |
| `--uninstall` | the same, then removes the entry, boots once so that an apply that was cut short is rolled back, ends the slideshows with the wallpapers from before, and stops; themes and settings stay |

Exit code 1 names what could not be undone. The
[packaging recipes](../../packaging/README.md) are built and tried this way.

## A second launch (COR-012)

A launch of `glint-daemon` may carry one intent. Exactly these are accepted;
everything else is `GLINT_CORE_INTENT_REJECTED`, exit code 2, before a core is
started or contacted.

| Argument | Request to the core |
|---|---|
| a local `PACKAGE.glint`, read by the strict source parser and made absolute | `theme-import`; never activates |
| `--manager`, or the link `glint-app:manager` | `manager-open` |
| `--use THEME` | `theme-use` |

A link can come from any web page, so the one accepted link only opens the
manager. No installer registers it yet; the Windows installer opens `.glint`
files with the manager.

`glint_core::hand_over` sends the request over the local endpoint of the user
([ADR 0010](../adr/0010-interprocess-for-local-ipc.md)). The core checks it as it
checks the CLI's, the launch prints the answer and ends with 0, or with 1 and the
core's error. While the core boots or is busy the launch tries again for 15 s,
then fails with `GLINT_CORE_HANDOFF_UNREACHABLE`; it repeats a request only when
the core said that it did nothing. With no core, the launch becomes the core and
sends itself the intent. The instance lock decides, so there is never a second
core on one data root.

For `manager-open` the core starts `glint-desktop` from its own directory,
without arguments, and not again while the one it started runs. It does not see a
manager that was opened another way, and it cannot bring a window to the front.

Tests: `cargo test -p glint-core --test second_launch_handoff` and
`cargo test -p glint-daemon-app --test handoff`, which uses the real program.

## Trust trade-off of the combined process

Running the daemon and the shell in one process means:

- **One failure domain.** A crash in surface hosting (a native window loop,
  a webview host) takes the state authority down with it. Installed state
  stays consistent because every write is a committed, journalled
  transaction and startup recovery repairs interrupted work, but the
  desktop loses its Glint surfaces until the process restarts.
- **One privilege set.** Surface hosting runs with the daemon's access to
  the database, the package store and the OS adapters. Theme JavaScript
  itself still runs in the webview engine's own renderer processes, so a
  renderer bug does not reach the core directly; an engine sandbox escape
  does (threat-model rows B4.7 and R1).
- **What still holds.** The single-writer rule is structural, not a
  convention: the shell crate cannot name the storage or installer types.
  Shell inputs are plain data. The single-instance lock (COR-002) keeps a
  second core from opening the same database.

## When to split (COR-007)

Split the shell into its own process, with its own ADR, when any of these
holds:

- a native surface host needs an event loop that cannot share a thread or
  process with the daemon (GTK main loop, AppKit main thread), or
- a renderer or host crash is observed to take the state authority down in
  testing, or
- the shell needs a lower-privilege token or sandbox than the daemon
  (RND-008), or
- the manager or CLI must keep talking to the daemon while surfaces
  restart.

The split replaces the in-process trait calls with IPC clients over the
transport COR-003 defines (`glint-ipc`); the contracts above do not change.
Today's protocol exposes reads of what each daemon stage reported,
`shutdown` and the typed theme operations; the stage calls themselves
become requests when the split needs them, as an additive protocol change.
