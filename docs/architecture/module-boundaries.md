# Module boundaries

Status: **foundation stage**. This page records where code goes. It does not
claim that the listed modules exist. A module is added only when a ticket
exercises it (PRJ-002), so the tree below grows ticket by ticket.

The responsibility map comes from
[system architecture](../plan/02-architecture/system-architecture.md).

## Layout

| Path | Holds | Rule |
|---|---|---|
| `apps/` | Executables (`glint` CLI, `glint-daemon`, the `glint-desktop` manager with its web UI; later the shell) | Thin: argument parsing and wiring only; logic lives in `crates/` |
| `crates/` | Rust libraries (`glint-schema`, `glint-package`, ...) | No OS-specific dependency outside `glint-windows`, `glint-linux` and `glint-macos` |
| `packages/` | JS/TS modules (`@glint/sdk`, theme runtime, types) | Published SDK surface is permission-scoped; no native access |
| `themes/default` | The bundled default theme | A real package with a static, script-free fallback panel. [THM-002 (#198)](https://github.com/Astraive/Glint/issues/198) owns the public SDK conversion. |
| `platform/` | Packaging resources (installers, icons, manifests) | No source code |
| `spikes/` | Throwaway feasibility code | Never shipped or imported by product code |
| `schemas/` | Published JSON Schemas | Labelled *proposed* until stabilized by tests and an ADR |
| `tests/` | The `glint-tests` harness, the cross-crate suites and shared fixtures | Never shipped; nothing in `apps/` or `crates/` depends on it ([conventions](../../tests/README.md)) |
| `fuzz/` | `cargo-fuzz` targets, a separate workspace on nightly Rust | Never shipped ([fuzzing](../security/fuzzing.md)) |
| `config/` | Bundled read-only application defaults (`default.toml`) | Embedded in the binary; user overrides live in the user-level `config.toml`, never here |

## Dependency direction

Allowed edges, enforced in CI by
[`scripts/check-crate-boundaries.py`](../../scripts/check-crate-boundaries.py)
(PRJ-004):

```text
apps/*  ->  crates/* (core and adapters)
glint-windows | glint-linux | glint-macos  ->  core crates, OS-binding crates
core crates (every other crates/*)  ->  core crates only
spikes/*  ->  anything;  nothing outside spikes/ -> spikes/*
```

| Rule | Fails when |
|---|---|
| R1 spike-never-imported | a `crates/*` or `apps/*` member depends on a `spikes/*` crate, directly or through other workspace crates |
| R2 core-no-adapter | a core crate reaches `glint-windows`, `glint-linux` or `glint-macos`, directly or transitively |
| R3 core-no-os-binding | a core crate depends directly on an OS-binding crate (`windows*`, `winapi*`, `webview2-com*`, `objc2*`, `cocoa*`, `gtk*`, `webkit2gtk*`, `wayland-*`, `x11*`, `zbus`, ...) |
| R4 app-no-os-binding | an `apps/*` member depends directly on an OS-binding crate; apps use adapters |
| R5 os-cfg-in-adapter | the source of a core crate or an app branches on the operating system (`cfg` with `target_os`, `target_family`, `target_vendor`, `windows` or `unix`), unless the file is a reviewed exception |

Rules are matched on workspace paths, so a new `crates/*` member is a core crate
by default. Only the three adapter names are exempt. Each failure names the
offending edge, for example `R3 core-no-os-binding: glint-core -> windows-sys`.

- **Direct only for OS-binding crates.** A portable dependency such as `dirs`
  or `rusqlite` pulls `windows-sys` under `cfg(windows)`; that is its business
  and is not flagged. Workspace edges are followed transitively.
- **All dependency kinds count**, including dev, build and target-gated ones.
- **Allow-list.** `ALLOW` in the script maps `(crate, dependency)` to a reason
  and needs a ticket named in its reason. The only entry is `glint-ipc` to
  `windows-sys` (COR-009, SEC-002): named pipe I/O with a deadline and the
  user at the other end of a pipe, in one module
  ([ADR 0010](../adr/0010-interprocess-for-local-ipc.md)).
- **The manager depends on `tauri`, not on its bindings.** `glint-desktop`
  (MGR-001) is the manager's window host, so it names `tauri` (a
  `cfg(windows)` dependency) directly; `tao`, `wry` and `webview2-com` arrive
  through it and are not flagged, by the direct-only rule above. The app
  names no OS-binding crate itself, so it needs no `ALLOW` entry. Adding a
  direct `windows*`, `tao` or `wry` dependency to it would still fail R4.
- **OS-specific code lives in the adapters.** `ALLOW_OS_CFG` in the script lists
  the files outside them that may branch on the OS, each with the predicates it
  may use and the ticket that needs it. They are small switches around a
  portable `std` or crate call (file modes, socket permissions, the base
  directory layout) or labels in diagnostics, and cannot move into an adapter
  because core crates must not depend on one. Only `glint-ipc`, `glint-storage`
  and `glint-diagnostics` may use `target_os`. An entry that no longer matches
  its file fails, so the list only shrinks unless a reviewer agrees to grow it.
  Tests are not scanned: they may choose what to run by OS.
- Run it locally with `python scripts/check-crate-boundaries.py` (needs
  `cargo`); `--self-test` runs synthetic metadata fixtures in
  `scripts/tests/test_crate_boundaries.py` without cargo.

## Current members

| Member | Ticket | State |
|---|---|---|
| `apps/cli` (`glint-cli`, binary `glint`) | PRJ-002, CLI-001, CLI-002, CLI-003, CLI-006, INS-005, INS-006, SRC-002, PRF-004 | Thin CLI: a dependency-free parser for the *proposed* command tree, one schema-versioned `--json` envelope ([`schemas/glint-cli-output-v1.schema.json`](../../schemas/glint-cli-output-v1.schema.json)) and stable exit codes (0 ok, 1 failure, 2 usage, 3 unsupported, 4 invalid-package, 5 permission-denied, 6 daemon-unavailable, 7 not-found, 8 timeout, and 9 to 18 for the other classes of the installer error taxonomy, each printed with a hint). `version` and `theme validate` (stages a directory or `.glint` through `glint-sources`/`glint-package`) are implemented, and so are `theme import/list/export/remove/use`, `safe-mode` (CLI-002) and `recover` (INS-005; all in `src/commands/theme.rs`): thin wiring onto `glint-installer` with the Glint home from `glint-storage` (`GLINT_HOME`); `build.rs` packs `themes/default` with the deterministic writer (build-dependency `glint-package`) and `src/default_theme.rs` embeds it with `include_bytes!` as the installer's `BundledTheme`, so safe mode never depends on the repository or the store; `tests/cli_roundtrip.rs` covers the workflow. Every other command parses its arguments and fails with `GLINT_CLI_NOT_IMPLEMENTED` (exit 3) naming its owning ticket. Contract in [CLI reference](../cli/reference.md); `tests/exit_codes.rs` validates real output against the schema. Routing (CLI-006, `src/ipc.rs`): with a core running the theme state commands go through its typed IPC operations (`glint-ipc` client, `glint-core` instance probe) and report `route: daemon`; with none they run offline; a core that holds the instance lock without IPC is exit 6, IPC timeouts exit 8; `tests/ipc_client.rs` drives a real `glint-daemon`. Diagnostics (CLI-003, `src/commands/doctor.rs`): `doctor` and `status` print what `glint-diagnostics` finds, redacted by default, `--include-sensitive` confirmed by `--yes`, `-o` support bundle; `tests/doctor.rs`. Profiles (PRF-004, `src/commands/profile.rs`): `profile list/create/set-surface/use`, offline through `glint_core::offline_operation` or through the core; `tests/profile_mix.rs` runs the same composition on both routes |
| `crates/glint-diagnostics` (`glint-diagnostics`) | CLI-003, MGR-009 | The read-only findings behind `glint doctor`, `glint status`, the support bundle and the manager's diagnostics (IPC snapshot, read-only database through `glint-storage`'s `rusqlite`), and the `Redactor` that replaces the user name, home, Glint paths and computer name (`src/report.rs`, `src/redact.rs`). Never opens the installer. Depends on `glint-core`, `glint-ipc`, `glint-platform`, `glint-schema` and `glint-storage` |
| `apps/daemon` (`glint-daemon-app`, binary `glint-daemon`) | COR-001, COR-002, COR-003, CLI-006, CAP-007, COR-012, SRF-005 | Thin host for the core runtime: selects the session's adapter through a `PlatformRegistry` of the three adapter crates, boots `platform_runtime`, prints each lifecycle event as one `glint-daemon: <event>` line, then serves local IPC through `CoreIpc` (`ipc listening <endpoint>`); shuts down on a `shutdown` line, an IPC `shutdown` request or when stdin closes (through a `ShutdownSignal`), closing subscriptions after the shutdown deltas; exit codes 0 clean, 1 failure (including an endpoint it cannot serve), 2 usage, 9 already running (a second launch asks the running instance over IPC and prints `already-running pid=<pid> ipc=<state>` without opening the database). `tests/process.rs` and `tests/ipc.rs` spawn the real binary with a temporary `GLINT_HOME`. Accepts theme operations over IPC (CLI-006: `operation_channel`, `run_serving`) |
| `apps/desktop` (`@glint/desktop` UI; `apps/desktop/src-tauri`: `glint-desktop`, binary `glint-desktop`) | MGR-001, MGR-002, MGR-004, MGR-009, MGR-011, MGR-012, PRF-004 | The manager ([ADR 0011](../adr/0011-manager-ui-stack-tauri-react-ui-sdk.md)): React 19 + UI SDK `0.1.0-beta.13` (exact pins, per-component imports) built by Vite into `apps/desktop/dist` and embedded in a Tauri 2 window. Navigation for Home, Discover, Installed, Customize, Preview, Integrations, Developer and Settings; Home (core status read over IPC, polled every 5 s, with an honest `unreachable` state per error category), Installed, Customize, Integrations and Settings exist. Installed (`src/installed`: `model.ts` holds the state and actions without React, `words.ts` the wording) lists every release with origin, version and the profiles that use it, and pins, exports, removes and uses them through the core. A `.glint` that is dropped on the window, opened with the manager or chosen in its dialog is reviewed first (publisher, source, signature, systems, permissions with reasons, how to revoke) and then installed only if it still is the reviewed package. Customize (`src/customize`, PRF-004) makes profiles, gives single surfaces to other themes and uses them. Integrations (`src/integrations`, MGR-009) shows capabilities, permissions and the adapter; Settings (`src/settings`, MGR-009) the settings in effect, which are changed in `config.toml`, and stops the core, turns safe mode on, undoes an interrupted change and saves a redacted report. Until it was seen once, `src/welcome` (MGR-011) takes Home's place. The other pages name their owning tickets. Brand palette as CSS variables mapped to the semantic `--glint-*` names with `light-dark()`, dark mode through `createColorScheme`/`Preferences`; `test/palette.test.ts` fails on green. `src/backdrop` draws the decorative WebGL 2 backdrop; `motion.ts` there holds its pure motion, size and placement rules, tested in `test/backdrop.test.ts` ([running the manager](../development.md#the-managers-backdrop)). Rust side thin: `bridge` (portable, tested on every OS in `tests/bridge.rs` against a real IPC server) reads `get-status`/`get-snapshot`/`ping` through the `glint-ipc` client with a 2 s deadline, and sends the theme and profile operations; it reads the diagnostics with `glint-diagnostics`; `files` keeps the paths of handed-over files and gives the page a number for each; `navigation` allows only the embedded origin and types every refusal; on Windows `host` answers exactly the commands in `commands.rs`, named in the app manifest (`build.rs`) and granted in `capabilities/main.json` with no Tauri core permission (`tests/security_allowlist.rs` tries them on Tauri's mock runtime); strict CSP in `tauri.conf.json`. `tauri` is a `cfg(windows)` dependency: on Linux and macOS the binary reports "unsupported" (exit 3), which is not platform support. Without `apps/desktop/dist` the crate compiles with `cfg(glint_desktop_no_ui)` and the binary explains how to build the UI. UI tests: `pnpm --filter @glint/desktop test` (Vitest: status mapping, command bridge, palette lint, the Installed model, the review's words, server-rendered smoke test); `e2e/window.mjs` uses the real window and a real core in the hosted Windows job |
| `crates/glint-schema` (`glint-schema`) | SCH-001, SCH-003, SCH-004, SCH-006, SCH-007, THM-004, PRF-001, PRF-002 | Parses and validates the *proposed* `glint.json` v1 theme manifest with stable `GLINT_MANIFEST_*` error codes and `GLINT_MANIFEST_WARN_*` warnings; negotiates `schemaVersion`, Glint, SDK and entrypoint versions with stable `GLINT_COMPAT_*` reasons ([manifest compatibility](manifest-compatibility.md)); [`schemas/glint-theme-v1.schema.json`](../../schemas/glint-theme-v1.schema.json) is the matching proposed JSON Schema. Pure package identity types (`PackageKey`, canonical `PackageOrigin`, `Sha256Digest`, `PackageRelease`) and `classify_install`, which applies the one-origin-per-key policy of the *proposed* [ADR 0006](../adr/0006-package-identity-and-origin-collisions.md) with stable `GLINT_IDENTITY_*` outcomes; the installed inventory that uses them is INS-004's. Parses the *proposed* `profile.json` and `profile.lock` v1 formats with stable `GLINT_PROFILE_*` codes, flags local-only values for export and verifies a lock against its profile, builds and writes canonical locks (`ProfileLock::new`, `to_json_string`) ([profile format](profile-format.md), schemas [`glint-profile-v1`](../../schemas/glint-profile-v1.schema.json) and [`glint-profile-lock-v1`](../../schemas/glint-profile-lock-v1.schema.json)). Parses `config.toml` layers and merges bundled defaults ([`config/default.toml`](../../config/default.toml)) with the user config, never applying package requests, with stable `GLINT_CONFIG_*` codes ([application config](application-config.md), schema [`glint-config-v1`](../../schemas/glint-config-v1.schema.json)). Owns the *proposed* semantic design token contract: the closed `TOKEN_REGISTRY`, `parse_tokens` for `tokens.json` v1 with stable `GLINT_TOKENS_*` codes (brand-constant names refused), WCAG `contrast_ratio` with `CONTRAST_REQUIREMENTS`, and `TokenFile::to_css` for the `--glint-*` custom property mapping with reduced-motion handling, and `validate_token_value` for a single value outside a file ([design tokens](design-tokens.md), schema [`glint-tokens-v1`](../../schemas/glint-tokens-v1.schema.json)) |
| `crates/glint-package` (`glint-package`) | PKG-001, PKG-003, PKG-004, PKG-008, PKG-009 | `inspect_archive` / `inspect_archive_in`: strict, bounded `.glint` (ZIP) reader that copies the archive into Glint-owned private staging while hashing it, validates the copy, its `glint.json` and its design tokens file (via `glint-schema`), and extracts into an immutable staging tree (module `seal`: file modes on Unix; the read-only attribute plus an inheritable deny entry set with the system's `icacls` on Windows, so the crate needs no OS binding); stable `GLINT_PACKAGE_*` error codes. `seal_entry` closes a whole store entry the same way; `unseal_entry`, `unseal_package_dir` and `remove_package_dir` lift the seal. Generated hostile-fixture suites in `tests/security.rs` and `tests/zip_edge_cases.rs`; the shared tokens corpus in `tests/tokens.rs`. `pack_directory`: deterministic packer (sorted entries, fixed timestamps and modes, Deflate, hidden files, `node_modules` and build tooling excluded, links refused) whose output always passes the reader; round-trip tests in `tests/roundtrip.rs`. The remote-reference and active-content scan (module `scan`, PKG-004) reads tags, attributes, character references and CSS as a browser does |
| `crates/glint-shell` (`glint-shell`) | COR-001, COR-006, SRF-005, SEC-003 | Surface presentation under the [surface rules](surfaces.md#what-a-theme-may-do-on-the-desktop-srf-005-sec-003): `ShellService` (`present`, `stage`/`promote`/`discard`, `status`, `close_all`) over a `SurfaceBackend`; surfaces open in order and close in reverse, a stage opens new surfaces beside the presented ones (COR-006), each work-area reservation (edge placement) released; per-surface backend failures are reported with an unsupported / permission-denied / unavailable / timeout / failure kind. `HeadlessBackend` records surfaces without touching the OS shell. Stable `GLINT_SHELL_*` codes; `tests/shell.rs`. Depends only on `glint-surfaces`: no daemon, storage or installer dependency, so it cannot write state |
| `crates/glint-sources` (`glint-sources`) | SRC-001, SRC-002 | `ThemeSource::{Registry, Git, LocalArchive, LocalDirectory, ArtifactUrl}` and the source-agnostic `PackageSource::stage` trait, which returns a `StagedPackage` (a `glint-package` candidate plus a `SourceOrigin` provenance record for the installer). `LocalSource` stages a local `.glint` through `inspect_archive_in`, and packs a local directory deterministically with `pack_directory` before inspecting it the same way; it never runs a build. Registry, Git and artifact URL backends are deferred to M4 and return `GLINT_SOURCE_UNSUPPORTED`; stable `GLINT_SOURCE_*` error codes. Generated-fixture tests in `tests/local_source.rs`. `parse_theme_source` (module `url`): pure parser for `registry/package[@version]`, `https`/`git+https` Git URLs with the *proposed* `#ref:subpath` fragment, `https` `.glint` artifact URLs and explicitly prefixed local paths; refuses every other scheme, SSH shorthand, option-like input, credentials, IP-literal and local hosts, network paths, control and invisible characters and ambiguous forms with stable `GLINT_SOURCE_URL_*` codes; table tests in `tests/url_parse.rs`. The CLI reads every path argument with it. No networking anywhere in the crate |
| `crates/glint-permissions` (`glint-permissions`) | CAP-004 | Portable exact-release and profile consent engine. Checks registered, manifest-declared capabilities against explicit SQLite grants. See [package consent](../spec/capabilities-v1.md#package-consent) for the trust boundary and unwired consumers. |
| `crates/glint-platform` (`glint-platform`) | CAP-001, CAP-002, CAP-003, CAP-005, CAP-007 | OS-independent capability vocabulary (no OS-specific dependency): validated namespaced `CapabilityId`, `Availability::{Supported, ReadOnly, PermissionRequired, Experimental, Unavailable { reason }}` (the reason is typed and never empty), `Capability` and `IntegrationEffect`; `CapabilityError` with stable kebab-case codes from the [capability errors table](../plan/02-architecture/capabilities-permissions-and-errors.md#capability-errors) plus `permission-denied`, `read-only`, `unknown-capability`, `timeout` and `adapter-failure`, each with UI guidance and an `ErrorCategory` (unsupported / permission / unavailable / timeout / failure). All types round-trip through JSON. `CapabilityService` discovers through a `CapabilityAdapter` trait (native adapters implement it in `glint-windows`/`glint-linux`/`glint-macos`), keeps a generation-numbered `CapabilitySnapshot` and sends a `CapabilityChange` to every subscriber on each availability transition; it fails closed (undiscovered or unadvertised capabilities are `unknown-capability`, a failed discovery turns every known capability `temporary-unavailable`). `mock::MockAdapter` reaches every state and scripts live transitions; `tests/mock_adapter.rs` covers them. The activation gate (`evaluate_manifest`, `gate_activation`) reads a `glint_schema::ThemeManifest` and a snapshot: unusable required capabilities refuse activation with a `theme-incompatible` `ActivationRefusal` listing every blocker (unless a declared fallback is usable), unusable optional ones only disable controls in the `ActivationReport`, and the caller's activation step runs only after the gate passes (`tests/capability_gate.rs`). `registry` holds the frozen v1 capability registry ([spec](../spec/capabilities-v1.md), [ADR 0009](../adr/0009-frozen-v1-capability-registry.md)): 43 IDs with read/write/present access, sensitivity, effect and platform notes; unregistered IDs fail closed in the service (`adapter-failure`), snapshot lookups (`unknown-capability`) and the gate (refused even when optional); `typescript_module` generates `packages/types/src/capabilities.ts` and `markdown_table` the spec table (drift-checked by `tests/registry.rs`). Depends only on `glint-schema` and `serde` |
| `crates/glint-linux` (`glint-linux`) | LNX-001, LNX-002, LNX-011, CAP-007 | `platform_adapter` gives the core the `SessionAdapter` of a Linux session, which names the desktop and explains what it lacks ([platform adapter](core-runtime.md#platform-adapter-cap-007)). `LinuxAdapter::discover_session` classifies caller-supplied XDG and display hints as Wayland, X11, unsupported, or unknown, keeping compositor and desktop identity separate. It distinguishes an advertised layer-shell version, an unadvertised protocol, an unobserved registry, and a typed observation error. For a known Hyprland instance it can form the [documented command socket path](https://wiki.hypr.land/ipc/) as an unverified candidate. Session discovery reads no environment, filesystem, or sockets, and reports no usable native capability. `cargo test -p glint-linux --test session --locked` covers repository-authored MIT synthetic environment/registry fixtures and runs through the hosted workspace suite. **Native Linux verification: pending/not run** ([LNX-006](https://github.com/Astraive/Glint/issues/209)); this is not Linux support evidence. See [read-only Hyprland IPC](#read-only-hyprland-ipc) and the separate [Sway and Niri workspace providers](compositor-workspace-observations.md), which decode caller-supplied replies and events without opening a connection. |
| `crates/glint-profiles` (`glint-profiles`) | PRF-001, PRF-002, PRF-003 | Pure, OS-free profile composition resolver: `resolve(profile, themes, default_theme, host)` applies the precedence default theme < base theme < surface override < user tokens/wallpaper < per-monitor < host restrictions (reduced motion, contrast safety, capability enforcement) and returns a deterministic `ResolvedPlan` with the winning `Layer` for every token, surface and the wallpaper, plus `Diagnostic`s with stable `GLINT_RESOLVE_*` codes ([profile format](profile-format.md#composition-and-precedence)). Themes come in through the `ThemeProvider` trait (`ThemeSet` in memory); an override never imports anything but its named surface. Locks (PRF-002, `src/lock.rs`): `generate_lock` pins each referenced theme to the exact installed release, `check_lock` reports profile/lock/installed drift with stable `GLINT_LOCK_*` codes, and `LockedThemes` hands out only pinned releases; an unusable override or base theme falls back per surface to the base theme, then the default theme, with a recorded `Fallback` and a `GLINT_RESOLVE_FALLBACK_TO_*` diagnostic. Diagnostics (PRF-003, `src/inspect.rs`): `inspect(profile, plan, facts)` gives one `SurfaceReport` per surface (source, override, host, capability, permissions, fallback) with host facts from the `HostFacts` trait; `tests/diagnostics.rs`. Golden plans in `tests/fixtures/`. Depends only on `glint-schema`, `glint-surfaces`, `semver` and `serde_json`; called by `glint-daemon` and `glint-installer` |
| `crates/glint-surfaces` (`glint-surfaces`) | SRF-001, SRF-002, SRF-003, SRF-005, SEC-003 | Portable surface catalog and definition parser (no OS-specific dependency): the fourteen standard `StandardSurface` kinds and namespaced `custom:<namespace>.<name>` kinds with their required `surface.*` and optional provider capabilities and placement/behaviour defaults (`CATALOG`); `SurfaceDefinition::parse` / `surface_definitions` validate a manifest surface `{entry, placement, behavior}` into `{id, kind, entrypoint, placement, behavior, capabilities}` with stable `GLINT_SURFACE_*` codes and JSON Pointers ([surfaces](surfaces.md)); `typescript_module` generates `packages/types/src/surfaces.ts` (drift-checked by `tests/typegen.rs`). Shared case corpus in `tests/package-fixtures/surfaces/`. Portable host lifecycle and placement discovery (`SurfaceBackend`), with OS-free headless implementation checked by `tests/backend_contract.rs`. Pure placement resolution over a caller-supplied display snapshot (`SurfacePlacement::resolve`); returns logical bounds, with topology fallback and safe-area clipping tested in `tests/placement.rs` ([coordinate and fallback rules](surfaces.md#logical-geometry-srf-003)). No OS display discovery or event subscription. Depends only on `glint-schema`, `glint-platform`, `serde` and `serde_json` |
| `crates/glint-core` (`glint-core`) | COR-001, COR-002, COR-003, COR-005, COR-006, COR-011, COR-012, CLI-006, CAP-007 | Single-process core runtime ([core runtime](core-runtime.md), ADR 0001): `Runtime` composes the daemon and shell through `DaemonService` and `ShellService` and walks the typed `BootStage`s `resolve-paths`, `acquire-instance`, `open-state`, `resolve-config`, `discover-capabilities`, `select-theme`, `start-shell`, emitting `LifecycleEvent`s (`LifecycleState` `created` / `starting:<stage>` / `ready` / `stopping` / `stopped` / `failed:<stage>`) with stable `GLINT_CORE_WARN_*` warnings for degraded outcomes; a failed stage releases what had started and returns a `CoreError` (`GLINT_CORE_*`, stage, category, wrapped component code). `shutdown` closes the shell, flushes state, then releases the instance lock, running every step; `ShutdownSignal` and `run_until` collect shutdown triggers. Single instance (COR-002, `src/instance.rs`): `InstanceLock` takes `File::try_lock` on `<data>/instance.lock` before the database is opened and writes an `instance.owner` record; a second instance fails with `GLINT_CORE_ALREADY_RUNNING` naming the owner pid; `probe_instance` detects a running core without locking; `tests/single_instance.rs` runs a real second process. `headless_runtime` (real daemon, headless adapter and backend) runs in CI; `tests/lifecycle.rs`. Local IPC (COR-003, `src/ipc.rs`): `CoreIpc` maps lifecycle events and boot reports onto the `glint-ipc` hub, `serve` binds the endpoint with a `Control` that fires the `ShutdownSignal`, `probe_ipc` asks a running core for its status; `GLINT_CORE_IPC_FAILED` wraps the `GLINT_IPC_*` code; `tests/ipc.rs`. Operations (CLI-006, `src/operations.rs`): `serve_with_operations` queues IPC theme operations to the runtime thread, `Runtime::run_serving`/`perform` run them on the daemon, re-select and re-present the theme and publish the change before answering. Profile apply (COR-006): `Runtime::apply_profile` runs the daemon's apply transaction with the shell as its surface host ([core runtime](core-runtime.md#applying-a-profile)); `theme-use` and `safe-mode` take the same path; `tests/profile_apply.rs`, `tests/boot.rs`, `tests/boot_profile_lock.rs`. Depends on `glint-daemon`, `glint-installer`, `glint-profiles`, `glint-shell`, `glint-storage`, `glint-ipc` and `serde_json` |
| `crates/glint-events` (`glint-events`) | COR-004 | In-process, single-owner event bus for typed audio, battery, clock, connectivity and workspace readings. Subscribing returns the latest observed snapshot for the requested topics and holds their provider leases. Each provider start supplies a distinct token for its observations; late callbacks from a retired lease cannot overwrite current state. Each reader has a bounded queue: pending volume readings coalesce; overflow requests one current snapshot. Sequence gaps from filtering or coalescing are normal here, unlike on the IPC wire. No native provider, wire or SDK integration, and no dependencies. |
| `crates/glint-system` (`glint-system`) | SDK-003 | Read-only simulator for dev, preview and tests (`mock::MockSystem`). An in-memory `Fixture` supplies scripted clock, audio, battery, network and workspace readings and per-topic typed start failures. Explicit steps publish only for live subscriptions through the real `glint-events` leases; a restarted subscription cannot see retired readings. Clone a fixture into a new simulator to replay from the beginning. Built-in demo and test samples are synthetic, repository-authored and MIT-licensed; no OS access, capability IDs, SDK/IPC format or preview wiring. Depends only on `glint-events`; behavior is checked in `tests/mock.rs`. |
| `crates/glint-renderer` (`glint-renderer`) | RND-001, RND-002 | What a theme's page may load ([renderer policy](../security/renderer-policy.md)): `AssetOrigin` serves the files of one installed release at `glint://p<digest>/` by exact name, after checking each file's digest; `RendererPolicy` answers asset requests with the CSP, decides navigations, frames and new windows, and keeps a bounded, redacted `RefusalLog`. Portable and unsafe-free: it names no webview, and native adapters do what it says. `tests/asset_origin.rs`, `tests/navigation_policy.rs`; the WebView2 test is in `glint-windows`. No product host uses it yet |
| `crates/glint-windows` (`glint-windows`) | WIN-001 | [Windows discovery](#windows-discovery-win-001): one availability per family for wallpaper, appbar, overlay, audio, battery, power source, network, apps and hotkeys, read from the running session. No provider is wired, so `CapabilityService` gets nothing usable from it, and no executable selects it yet (CAP-007). `tests/webview_policy.rs` runs the `glint-renderer` policy in a real WebView2 |
| `crates/glint-macos` (`glint-macos`) | MAC-001, MAC-004 | [Discovery](#macos-discovery-mac-001) reports seven unavailable adapter-local families. The macOS-only [AppKit status item backend](#macos-owned-status-item-mac-004) is not wired to an executable or theme. No runtime support is claimed. |
| `crates/glint-ipc` (`glint-ipc`) | COR-003, COR-009, CLI-006, INS-005, INS-006, INS-009, MGR-004, MGR-009, PRF-004, SEC-002 | Versioned, typed local IPC ([core runtime](core-runtime.md#local-ipc), [ADR 0010](../adr/0010-interprocess-for-local-ipc.md)): length-prefixed JSON frames (64 KiB requests, 1 MiB responses) with `FrameError`s; `hello`/`welcome` negotiation over `VersionRange` (API version 1); `RequestEnvelope` (`request_id`, `api_version`, closed `GlintRequest` set) and `ResponseEnvelope` (`Outcome` of a typed `ResponseBody` or an `IpcError` with stable `GLINT_IPC_*` codes and categories); `decode_client_frame` tells unknown request types from malformed frames. `Hub`: snapshot (`CoreSnapshot`), sequence numbers, bounded subscriber queues with lag resync; `serve` answers reads from the snapshot and hands `shutdown` to a `Control`, caps connections, streams subscriptions (deltas, heartbeats, resync snapshots, `closed`); `Client` with per-request deadlines, `Subscription` with gap detection (`SubscriptionState`) and `reconnect`. Endpoint (`endpoint` module): random-suffix named pipe with a DACL for the current user only on Windows, `0600` socket in the data root on Unix, recorded in `<data>/ipc.endpoint`; the transport is the portable `interprocess` crate. Server and client each refuse a peer of another user (SEC-002, `src/stream.rs`); the server drops stalled, silent and unread connections after a deadline and limits connections per client process, counted in the status reply (COR-009). `src/windows.rs` holds the crate's only unsafe code and its reviewed `windows-sys` exception to R3. Tests: `tests/codec.rs`, `tests/golden.rs` (fixtures in `tests/fixtures/`), `tests/loopback.rs`, `tests/server_deadlines.rs` and `tests/access_control.rs` (real transport; the last also with a second OS account in CI). Typed theme operations (CLI-006, `operations` module): `theme-list`, `theme-import`, `theme-use`, `theme-remove`, `theme-export`, `safe-mode`, `recover-apply`, `theme-review`, `theme-pin` and the four `profile-*` ones (PRF-004) handed to `Control::operate` (default `GLINT_IPC_OPERATION_UNSUPPORTED`), `GLINT_IPC_OPERATION_FAILED` with an `OperationFailure`, `state`/`theme` deltas; failures, the theme fallback and warnings name their installer taxonomy class. Depends on `glint-storage`, `interprocess`, `serde`, `serde_json` (and `nix` on Unix, `widestring` and `windows-sys` on Windows) |
| `crates/glint-daemon` (`glint-daemon`) | COR-001, COR-005, COR-006, COR-011, CLI-006, INS-005, INS-006, PRF-004 | Per-user state authority and the only writer of profile and package state: the only holder of the `Installer`. `DaemonService` stages: `open_state` (database, installer lock, `recover_pending`), `resolve_config` (bundled defaults + user `config.toml`, rejected config reported), `discover_capabilities` (`CapabilityService` over any adapter; `Daemon::headless` advertises nothing), `select_theme` (the active profile through its lock, integrity checks, `evaluate_manifest` and the `glint-profiles` resolver, `src/resolution.rs`, or the embedded default theme with a typed `FallbackReason`; surfaces with unusable required capabilities are skipped; a drifted lock is reported with a migration offer), `shutdown` (active-theme record mirrored, database closed, lock released). `theme_operation` (CLI-006) runs list/import/use/remove/export/safe mode on its own installer; `build.rs` embeds the bundled default theme archive (`BUNDLED_DEFAULT_THEME`, build-dependency `glint-package`). `plan_apply` and `apply` (COR-006, `src/apply.rs`) turn an `ApplyRequest` into a `DesiredState` and commit it with the native adapters given to `Daemon::with_native_adapter`. `src/profiles.rs` (PRF-004) lists, creates and composes profiles; `offline_operation` runs the same operations when no core does. Stable `GLINT_DAEMON_*` codes; `tests/daemon.rs`, `tests/profile_lock.rs`. Never depends on `glint-shell` |
| `crates/glint-installer` (`glint-installer`) | INS-003, INS-004, INS-005, INS-006, INS-009, PKG-005, CLI-002, COR-011, PRF-004 | `Installer::open` takes the exclusive installer lock (`File::try_lock`, released on crash), opens `glint-storage` and runs `recover_pending`. `install(candidate, origin)` moves a `glint-package` candidate staged under `<data>/staging` into the immutable content-addressed store `<data>/store/<sha256>` (`source.glint`, immutable `root/`, `install.record`) with one rename, journalled in `install_journal` (migration 002) and committed with the package row in one transaction; the entry is then sealed, so nothing in it can be added, changed or deleted; re-installing an intact digest is a no-op, and a damaged or missing entry is replaced under the same journal without touching its record or references; activation only with `InstallOptions::activate`. `remove(digest)` refuses releases referenced by any profile (base theme or install lock) and moves the entry to `<data>/trash` under the same journal. Retention (INS-009): nothing is removed by itself; `profiles_using` names what still needs a release, `set_pinned` keeps one that nothing uses (`GLINT_INSTALL_PINNED`), and `remove_with_fallback` first gives every profile that uses it the bundled default theme in one transaction (`tests/retention.rs`). `recover_pending` rolls back uncommitted installs, undoes or finishes removals, empties staging and trash, and re-indexes verified store entries after database recovery. Named `FaultPoint`s and a `FaultInjector` simulate crashes; `tests/transaction.rs`. Stable `GLINT_INSTALL_*` codes. Provenance and identity (INS-004, `src/provenance.rs`): each package row and `install.record` carry the ADR 0006 origin (`package_origin` maps a `SourceOrigin`: local kinds to `local`, Git/artifact/registry URLs to their prefixed forms), registry, Git commit, local path, signing status and retrieval time (migration 004); every install is classified with `glint_schema::classify_install` against the installed releases of its key, and `DigestConflict`/`OriginCollision` are refused as `GLINT_INSTALL_IDENTITY_CONFLICT` carrying the `GLINT_IDENTITY_*` outcome; tests in `tests/provenance.rs` reproduce the ADR's table. `apply(plan, surfaces, adapters)` (INS-005, `src/rollback.rs`): validates the target and adapters, requires approval for changes whose `NativeAdapter` lacks `RestoreSemantics { can_snapshot, can_restore }`, snapshots every setting, journals the prior active profile and the planned changes (`apply_journal`/`apply_native`, migration 003), stages surfaces beside the old ones through `SurfaceHost`, marks each native change `applying`/`applied` around the adapter call, and commits activation together with the journal deletion; on failure it restores in reverse and returns a `RollbackReport` (`GLINT_APPLY_ROLLBACK_INCOMPLETE` when anything stayed changed). At startup `RecoveryReport::pending_apply` exposes an interrupted apply and `recover_apply(adapters)` rolls it back; tests in `tests/rollback.rs`. Error taxonomy (INS-006, `src/failure.rs`): `InstallerFailure` gives each class of the [plan's taxonomy](../plan/05-distribution/installer-lifecycle-and-updates.md#error-taxonomy) a stable name, a CLI exit code, a message and a hint; `InstallError::failure` and `ApplyError::failure` classify every installer, package and source error; `tests/errors.rs` checks the table and generates `packages/types/src/installer-failures.ts` for the manager. Native adapters and the surface host are traits here; their OS implementations live in the native host crates. `export(digest, dest)` (PKG-005, `src/export.rs`): copies the stored archive byte for byte (never `install.record`, the database, grants, profiles or other local state), checks the copy against the digest and through the strict reader and moves it into place, so re-importing it is a no-op whichever ZIP tool wrote it. Codes `GLINT_INSTALL_STORE_CORRUPT`, `GLINT_INSTALL_EXPORT_FAILED`, `GLINT_INSTALL_EXPORT_DESTINATION_INVALID`; tests in `tests/export.rs`. Front-end operations (CLI-002, `src/bundled.rs`): `BundledTheme` wraps the embedded default theme archive; `ensure_bundled` installs it through the normal reader and store (origin `local`, locator `bundled:official.default`) and repairs a damaged entry; `import` installs a staged package without activating and refuses the reserved `official.default` ID with other bytes (`GLINT_INSTALL_RESERVED_ID`); `find` resolves `ID`, `ID@VERSION`, digests and the `default` alias (`GLINT_INSTALL_AMBIGUOUS`); `use_theme` activates in the active profile (or `default`); `safe_mode` activates the bundled theme in the separate `safe-mode` profile; `open_for_safe_mode` opens the installer even when this build cannot use the database, and moves store and trash entries it cannot read next to the old one instead of deleting them; tests in `tests/bundled.rs`. Profile documents (COR-011, `src/profile.rs`): every activation commits `profile.json` and `profile.lock` with the active profile, mirrors the pins into the install locks and writes the files ([profile format](profile-format.md#files-activation-and-boot)); `profile_state` returns the last known-good profile with findings, `verify` checks a release against its content address; `create_profile` and `save_profile` (PRF-004) store a composition with its lock and keep a `profile.json` the user edited beside the new one; tests in `tests/profile_documents.rs` |
| `crates/glint-storage` (`glint-storage`) | INS-001, INS-002 | `GlintPaths`: Glint's configuration, data and cache roots from the OS base directories via `dirs` ([ADR 0007](../adr/0007-dirs-for-os-path-resolution.md)): `{RoamingAppData}\Glint` + `{LocalAppData}\Glint\data`/`cache` on Windows, `~/Library/Application Support/Glint` (+ `data/`) and `~/Library/Caches/Glint` on macOS, `$XDG_CONFIG_HOME`/`$XDG_DATA_HOME`/`$XDG_CACHE_HOME` + `glint` elsewhere. `GLINT_HOME` (absolute only) or `GlintPaths::under_root` moves all three under one directory. Derives every file Glint writes (database, active-theme record, store, staging, trash, installer lock, single-instance lock and owner record, IPC endpoint record and Unix socket) inside the roots; `check_within` refuses anything else; `ensure_dirs` creates only Glint-owned directories (`0700` on Unix) and refuses files, symlinks and junctions in their place. Stable `GLINT_STORAGE_*` codes with an unsupported / permission-denied / unavailable / timeout / failure category. Tests in `tests/paths.rs`. `Storage`: the SQLite state database (rusqlite, bundled SQLite 3.54.1, [ADR 0008](../adr/0008-rusqlite-with-bundled-sqlite-for-state.md)); numbered migrations in `src/migrations/` (001: packages, grants, profiles, install locks, active profile; 002: install journal; 003: apply journal; 004: provenance; 005: profile-scoped grants; 006: profile documents; 007: package pins) applied one transaction each with `user_version`; a failed migration rolls back and `read_active_theme` still reads the old schema; a corrupt database (not a database, failed `quick_check`, missing tables of an applied migration) is quarantined and recreated with the active theme restored from the mirrored `active-theme.record`; a newer schema is never touched, except that `open_or_set_aside` (safe mode only) moves a database this build cannot use aside, unchanged, starts a fresh one and names the settings of an apply left unfinished in the old one; a full disk, a read-only or busy file is an error instead. Tests in `tests/migrations.rs`. Re-exports `rusqlite` for the installer |
| `tests` (`glint-tests`) | QA-001, SEC-007 | Test harness and cross-crate suites, never shipped: `Sandbox`, `FakeHost` and `FakeClock` in `tests/harness/`; `integration` runs the real core, daemon and installer on the fake host, `e2e` drives the built `glint` and `glint-daemon`, `fuzz-regressions` replays fuzz input. Enables the test-only `fake-clock` feature of `glint-storage`, which fixes `unix_now` on one thread ([conventions](../../tests/README.md)) |
| `spikes/windows-appbar` (`spike-windows-appbar`) | SPK-001 | Throwaway Win32 appbar + WebView2 host; Windows only (stub that reports "unsupported" elsewhere); findings in [the spike report](../research/spikes/windows-appbar.md) |
| `spikes/package-security` (`glint-spike-package-security`) | SPK-007 | Throwaway bounded `.glint` validator and hostile ZIP fixture sweep; findings in [package security spike](../research/spikes/package-security.md); never imported by product code |
| `spikes/windows-system-providers` (`spike-windows-system-providers`) | SPK-010 | Throwaway Core Audio, Network List Manager / WinRT network and battery provider probe with a spike-local `Availability` mapping; Windows only (stub that reports "unsupported" elsewhere); findings in [the spike report](../research/spikes/windows-system-providers.md); never imported by product code |
| `spikes/webview2-baseline` (`spike-webview2-baseline`) | SPK-008 | Throwaway WebView2 host for one React probe panel (bundle built from `web/`, which sits outside the pnpm workspace, and committed as `assets/app.js`); Windows only (stub that reports "unsupported" elsewhere); findings in [WebView2 rendering baseline](../research/spikes/webview2-baseline.md); never imported by product code |
| `spikes/linux-layer-shell` (`spike-linux-layer-shell`) | SPK-003 | Throwaway GTK 4 layer-shell panel with WebKitGTK; the host needs Linux and `--features gtk` (stub that reports "unsupported" otherwise); findings in [the spike report](../research/spikes/linux-layer-shell.md); never imported by product code |
| `spikes/macos-overlay` (`spike-macos-overlay`) | SPK-005 | Throwaway AppKit window with WKWebView and a wallpaper setter; macOS only (stub that reports "unsupported" elsewhere); shares assets and policy with the Linux spike; findings in [the spike report](../research/spikes/macos-overlay.md); never imported by product code |
| `themes/default` (`official.default`) | THM-001 | Bundled fallback theme and a real `.glint` package: v1 manifest with no required capability (`surface.panel` optional) compatible with every Glint build, graphite/silver `theme/tokens.json` (provisional until THM-004), a static script-free panel surface, `assets/preview.svg` and MIT `LICENSE`; repository-owned, no remote references, not a pnpm workspace package. `crates/glint-package/tests/default_theme.rs` packs it deterministically and runs it through the strict reader; the SDK surfaces arrive in THM-002 |
| `packages/types` (`@glint/types`) | SRF-001, CAP-005, INS-006 | Shared TypeScript types; `src/surfaces.ts` is generated from `crates/glint-surfaces` (surface kinds, placement/behaviour vocabularies and interfaces, catalog, error codes) and checked against the shared surface case corpus; `src/capabilities.ts` is generated from the `glint-platform` capability registry (the closed `CapabilityId` union, which the surface types use); `src/installer-failures.ts` is generated from the `glint-installer` error taxonomy (code, exit code, message, hint) and used by the manager |
| `packages/theme-schema` (`@glint/theme-schema`) | SCH-002, PKG-009 | TypeScript types generated from `schemas/glint-theme-v1.schema.json` and `schemas/glint-tokens-v1.schema.json` (CI fails on drift) and validators that mirror the Rust parsers; both sides run the shared corpora in [`tests/package-fixtures/`](../../tests/package-fixtures/README.md) and must agree on every verdict, code and pointer |

## Read-only Hyprland IPC

LNX-002 adds an unwired, Linux-only `glint_linux::hyprland::HyprlandProvider`.
A trusted caller must explicitly choose the absolute instance directory.
Discovery's candidate is metadata only, not authorization or peer authentication.
The provider neither scans for sockets nor uses a process environment fallback.

The provider opens one short-lived command connection per typed, fixed JSON
query (monitors, workspaces, and mapped windows), and subscribes separately
over the read-only event socket. A snapshot is composed of fresh replies,
not an atomic cross-collection transaction. The subscription opens the event
connection before the snapshot so changes during the reads can be detected.
A lost or invalid stream is retired, including partial bytes; a retry returns a
new snapshot before reporting any change on the replacement stream. Events
invalidate collections; their payloads are not exposed or applied as deltas.
Window titles, classes, process IDs and monitor serials are not retained.

The blocking calls are intended for a worker, not a UI/event-loop thread.
Command I/O and event polling have bounded deadlines; command replies and
newline-delimited event frames have size limits. Unsupported platform,
unavailable endpoints, timeouts, denied access and invalid data are
distinguished with typed errors. There is no capability registry, permission,
core, SDK, or application wiring, and no compositor mutation.

In-memory provider fixtures (`cargo test -p glint-linux --lib --locked`) and
isolated synthetic Unix socket fixtures
(`cargo test -p glint-linux --test hyprland --locked`) are original
repository-authored MIT fixtures. Their wire shapes reference the
[Hyprland 0.51.0 IPC documentation](https://wiki.hypr.land/0.51.0/ipc/)
and [tagged command implementation](https://github.com/hyprwm/Hyprland/blob/v0.51.0/src/debug/HyprCtl.cpp).
Hyprland runtime compatibility and clean native hardware remain **pending/not
run** under [LNX-006](https://github.com/Astraive/Glint/issues/209); neither
fixture type nor compilation establishes Linux desktop support.

## Manifest source of truth

The Rust parser in `crates/glint-schema` is the authority for manifest rules.
`schemas/glint-theme-v1.schema.json` is the single source for TypeScript
types: `packages/theme-schema/scripts/generate-types.mjs` (pinned
`json-schema-to-typescript`) writes `src/generated/manifest.ts`, and its
`--check` mode (`corepack pnpm@10.18.0 --filter @glint/theme-schema check`)
fails when the committed file differs. Rust tests keep the schema's field set
aligned with the parser, and the shared fixture corpus keeps the two
validators' behaviour identical. Design tokens follow the same pattern:
`schemas/glint-tokens-v1.schema.json` is the source of
`src/generated/tokens.ts`, and a Rust test keeps the schema's token names and
value kinds equal to `TOKEN_REGISTRY`.

## Capability ownership

`crates/glint-platform` owns the capability vocabulary, the capability
service and the activation gate. Notes on the current split:

- **Registry of known capability IDs** (CAP-005). `glint_platform::registry`
  is the single source of truth ([spec](../spec/capabilities-v1.md),
  [ADR 0009](../adr/0009-frozen-v1-capability-registry.md)).
  `glint-package` derives `known_capabilities()` / `is_known_capability()`
  from it (the provisional `PROVIDER_CAPABILITIES` list is gone);
  `glint-surfaces` resolves catalog IDs through it and tests that every
  catalog capability is registered; `glint-schema` stays syntax-only because
  it cannot depend on `glint-platform`. Unregistered IDs fail closed in the
  package reader, the capability service, snapshot lookups and the
  activation gate.
- **Activation gate location.** CAP-003 proposed
  `crates/glint-core/src/capability_gate.rs`. The gate stays in
  `crates/glint-platform/src/capability_gate.rs` as a pure function plus
  `gate_activation`: `glint-core` (COR-001) only orchestrates, and the
  daemon calls `evaluate_manifest` when selecting a theme for presentation.
  A requested activation also passes through `gate_activation` **before**
  the installer writes profile state. The offline CLI uses the same path
  with an empty (undiscovered) snapshot. A refusal keeps the previous
  profile, digest and revision; it does not select the bundled fallback.
  Import checks are advisory and never activate. The IPC import/activation
  replies carry registered capability IDs and stable reason codes for human
  presentation, not native adapter messages or permission grants.
- **Fallbacks.** The v1 manifest has no fallback field (`integrations` is
  rejected), so manifests declare none; `CapabilityRequirements::with_fallback`
  is the hook for the format version or profile resolver that adds them.

### Windows discovery (WIN-001)

`WindowsAdapter::discover()` asks the running session, through documented
user-level calls and without changing a setting:

| Family | Asked | Reported |
|---|---|---|
| Wallpaper | `IDesktopWallpaper` monitor count, the `NoChangingWallPaper` policy | supported; read-only under the policy; unavailable without a monitor |
| Appbar | taskbar position through `SHAppBarMessage` | supported; temporarily unavailable while Explorer is down |
| Overlay | monitors, desktop composition | supported, or why not |
| Audio | default output endpoint and its volume | supported; `hardware-unavailable` without a device |
| Battery, power source | `GetSystemPowerStatus` | read-only; `hardware-unavailable` without a battery |
| Network | Network List Manager | read-only, also while offline |
| Apps | first item of the shell's Apps folder | supported |
| Hotkey | registers Ctrl+Alt+Shift+F24 for an instant | supported |

A session without an interactive desktop reports `unsupported-session`, a denied
call `permission-required`, and a probe that takes longer than 5 s
`temporary-unavailable`. The map holds no device, network or application names.

The map says what the host offers, not what Glint can use. The
`CapabilityAdapter` view keeps the host's reason where something is missing and
reports everything else as `not-advertised`, because no provider exists yet.
`cargo test -p glint-windows --test discover -- --nocapture` prints the map and
compares it with what PowerShell reports. CI runs it on the hosted Windows Server
desktop. **A run on the Windows 11 host is still due.**

### macOS discovery (MAC-001)

`MacosAdapter::discover()` builds a serializable, adapter-local inventory of
Glint-owned windows, status items, wallpaper, displays, audio, power and apps.
All seven are `Unavailable(NotAdvertised)` because no native providers are wired
to discovery. Discovery neither probes the OS nor infers support from
permissions. No native actions are exposed through this adapter.

The `CapabilityAdapter` projection used by `CapabilityService` reports only
matching v1 registry entries: `native.status-item.create`,
`native.wallpaper.set`, `system.audio.read`, `system.audio.write`,
`system.battery.read`, `system.power.source.read`, `system.power.sleep` and
`system.power.shutdown`. It takes their IDs and effects from the registry, keeps
them unavailable and does not change the SDK contract. There is no exact v1
entry for owned-window lifecycle, display enumeration or an apps provider.
Other apps' windows, display brightness and launcher presentation are not
substitutes.

The focused command `cargo test --locked -p glint-macos --test discover`
exercises repository-authored synthetic cases. The Rust workspace CI matrix,
including macOS, includes these cases in `cargo test --workspace --locked`.
These are portable checks. Native macOS behavior is **not run** and no support
is claimed.

### macOS owned status item (MAC-004)

On macOS, [`StatusItemBackend`](../../crates/glint-macos/src/status_bar/appkit.rs)
borrows the host's existing `NSApplication` and requires an AppKit main-thread
marker. Construction does not initialize AppKit or create UI. Only an explicit
`create` on the running host registers an item labeled **Glint**. The backend
owns one item at a time. It retains the item and the bar that registered it,
and removes that exact item on setup failure, explicit removal, or drop.
Duplicate creation fails; removing when empty has no effect. The host removes
or drops the backend before AppKit shutdown.

This does not control the macOS menu bar or other apps' items, guarantee item
visibility, or implement placement, menus, shell surfaces, or work-area
changes. There is no permission flow, executable wiring, IPC or theme call
path. The existing `native.status-item.create` capability is reported
separately from surface capabilities and remains `Unavailable(NotAdvertised)`
until a verified host is wired; compiling this module does not make it usable.

The portable tests in `glint-macos` use repository-authored synthetic state and
do not invoke AppKit. The existing macOS Rust workspace CI job compiles the
target-gated module and runs the same synthetic tests. No real status item is
created in CI. Physical macOS testing is **not run**, including item visibility
and removal on Intel and Apple Silicon, menu bar overflow, notched and external
displays, and Spaces or fullscreen transitions.

## Toolchain pins

- Rust `1.95.0` via [`rust-toolchain.toml`](../../rust-toolchain.toml) (edition 2024, resolver 3).
- Node.js `24.24.0` is pinned for CI via [`.node-version`](../../.node-version). [`package.json`](../../package.json) declares Node.js `>=24.0.0` and pins pnpm `10.18.0` via `packageManager` (run through Corepack).
- Manager: Tauri `2.13.1` / `tauri-build` `2.8.1` (as locked), React `19.3.1`, UI SDK `0.1.0-beta.13`, Vite `8.4.4` ([ADR 0011](../adr/0011-manager-ui-stack-tauri-react-ui-sdk.md)).
- The workspace build and test results for [PRJ-002 (#13)](https://github.com/Astraive/Glint/issues/13) are from hosted CI. A clean-clone build on a physical Windows 11 host was not run and is deferred.
