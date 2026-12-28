# Glint threat model

| Field | Value |
|---|---|
| Ticket | SEC-001 (epic SEC-EPIC, milestone M0) |
| Revision | 19, 2026-12-28: downloads, printing and dropped files of a page, what a theme may reserve and the recovery shortcut (WIN-004, WIN-013), rows B4.3, B4.4, B9.1 and B9.3. 18, 2026-12-24: start at sign-in and uninstalling (COR-008), SBOMs (REL-007) and the audit script (SEC-006), rows B9.8, B10.2 and B10.4. 17, 2026-12-23: untrusted registry metadata, preview pictures and updates in the manager (MGR-006, MGR-013), rows B3.6 and B7.4. 16, 2026-12-23: the preview host, crash handling and the hostile renderer suites (RND-004, RND-006, RND-007, RND-009, MGR-003), rows B4.1, B4.2, B4.5, B4.8, B4.9, B7.4, H01, H08 and H09. 15, 2026-12-23: themes from Git and the offline mode (SRC-003, SRC-004, SRC-006, SRC-007, INS-007), rows B6.1 to B6.4, B6.8 to B6.10, B8.4 and H03. 14, 2026-12-23: the HTTPS client, registry indexes and `.glint` links (REG-001 to REG-004, SRC-005), rows B6.1, B6.2, B6.5 to B6.8, B6.10 and H05. 13, 2026-12-23: the renderer bridge (RND-003, SDK-004, SDK-005), rows B4.1, B4.2, B4.6, B5.8 and H09. 12, 2026-12-23: a second launch's intent (COR-012), capability refresh (CAP-007) and the surface rules (SRF-005, SEC-003), rows B2.9, B7.3, B9.2, B9.3 and B9.4.  11, 2026-12-23: handle-relative staging, one limit on full paths, package integrity lists and profile packages (PKG-006, PKG-007, PRF-006), rows B1.2, B1.3, B2.6, B7.8 and H11. 10, 2026-12-23: revoking permissions from the CLI and the Wayland registry probe (CLI-003, CLI-004), rows B7.3 and B7.6. 9, 2026-12-23: profile operations and the manager's settings and diagnostics commands (PRF-004, MGR-009), rows B7.3, B7.4 and B7.6. 8, 2026-12-23: theme asset origin and renderer policy (RND-001, RND-002) after the host spikes, rows B2.8, B4.3, B4.4 and H04. 7, 2026-12-22: the manager's theme commands and window guard (MGR-002, MGR-004, MGR-012), rows B7.3 and B7.4. 6, 2026-12-22: IPC deadlines, slot limits and access control (COR-009, SEC-002), rows B7.1, B7.2, B7.4, B7.5, B7.8. 5, 2026-12-10: reconcile development evidence with Glint main `ae3d0fc` and link published hazard owners. 4, 2026-11-25: redacted diagnostics (CLI-003), row B7.6. 3, 2026-11-25: CLI routing through the core (CLI-006), rows B7.3, B7.7, B7.8. 2, 2026-11-24: local IPC transport (COR-003, ADR 0010), rows B7.1, B7.2, B7.3, B7.5, B7.7. 1, 2026-11-23, against `main` at `e4e1460` |
| Method | Data-flow diagram, trust boundaries, STRIDE per boundary, hazard register with owner tickets |
| Review state | Development threat model; this revision is for review, not release sign-off |
| Next review | See [review triggers](#review-triggers) |

## Read this first

Glint has **unreleased development source**. The status below is based on
[Glint main at `ae3d0fc`](https://github.com/Astraive/Glint/commit/ae3d0fc15fabfa1b4aca1ccb0503eafe2668f37e),
not a published binary or a release security audit. The workspace includes
the [manifest parser](../../crates/glint-schema/src/lib.rs),
[package validation and staging](../../crates/glint-package/src/lib.rs),
[local import sources](../../crates/glint-sources/src/lib.rs), installer and
store, [headless core and local IPC](../architecture/core-runtime.md#local-ipc),
the [CLI](../cli/reference.md) and a Windows manager scaffold. Tests for
individual controls do not establish end-to-end renderer confinement,
permission enforcement, or release readiness. The
[package security](../research/spikes/package-security.md) and
[Windows appbar](../research/spikes/windows-appbar.md) spikes are separate
prototypes, not shipped product controls.

The model covers both existing and proposed flows. Follow each row's status
and evidence; a planned mitigation or stop condition is a requirement, not
a claim that current binaries enforce it. Primary hazard owners link to the
published issues. Other ticket IDs identify related work. The frozen
[planning archive](../plan/README.md) records design proposals, not current
implementation or supported behavior.

### Status legend

| Status | Meaning |
|---|---|
| **Implemented** | Product code on `main` enforces it and a named test or check proves it |
| **Prototyped** | Throwaway spike code demonstrated it on the Windows 11 host; product code must still be written and tested |
| **Planned** | Only a design statement and an owner ticket exist |
| **Gap** | No ticket owns it yet; see [backlog gaps](#backlog-gaps) |

## Scope

In scope: everything Glint will run or read on a user's machine, and the
distribution paths that feed it.

- The Glint core (daemon and shell; one process for the MVP), the theme
  renderers, the `@glint/sdk` bridge, the manager app and the `glint` CLI.
- `.glint` packages, local theme directories, the official `glint-library`
  registry, custom registries, independent Git repositories and direct
  artifact URLs.
- OS adapters on Windows, Linux and macOS, through their capability model.
- This repository's build and CI pipeline, as far as it produces Glint.

Out of scope: see [non-goals](#non-goals). The `glint-library` repository
has its own CI and review process (LIB/LQA epics); this model covers only how
Glint *consumes* it.

Hands-on evidence comes from one Windows 11 machine. Hosted CI compiles and
tests the workspace on Windows, Linux and macOS; this is not native desktop
or webview verification. See the [development workflow](../development.md#current-repository-tooling-and-prerequisites).

## System description

### Components

| Component | Role | Trust | Exists today |
|---|---|---|---|
| Core process (`glint-daemon` + `glint-shell`) | Owns installed state, grants, profiles and the event bus; talks to OS adapters; hosts surfaces and supervises renderers. One process in the MVP (COR-001); split later (COR-007) | Trusted native code, runs as the logged-in user, never elevated (COR-008) | Partly: `glint-core`, `glint-daemon`, `glint-shell` and the binary `glint-daemon` (COR-001), with a surface host on Windows (WIN-003, WIN-004) and none elsewhere |
| Theme renderer | A webview (WebView2, WKWebView, WebKitGTK) running a package's compiled HTML/CSS/JS for one surface or trust group | **Untrusted** | WebView2 on Windows (WIN-004); the other two in spikes only |
| Declarative theme content | Tokens, layouts and assets rendered by Glint's own default surfaces | Untrusted data | Static bundled fallback and its manifest, tokens and assets ([THM-001](../../themes/default/README.md)); no claim of a verified production renderer |
| SDK bridge | Allow-listed message protocol between a renderer and the core, checked against grants and capabilities | Boundary | Spike only (fixed-string messages) |
| Package reader | Reads and validates `.glint` ZIP archives into staging | Parses untrusted input | [Development reader and staging](../../crates/glint-package/src/lib.rs) with [archive limit tests](../../crates/glint-package/tests/security.rs); release-gate verification pending |
| Manifest parser | Parses `glint.json` | Parses untrusted input | **Yes** (SCH-001) |
| Source resolvers | Local file/directory, Git, artifact URL and registry sources | Fetch untrusted input | [Local archive and directory staging](../../crates/glint-sources/tests/local_source.rs); remote Git, artifact and registry fetch not implemented |
| Registry client | Fetches and caches `registry.json` indexes | Fetches untrusted metadata | No |
| Installer and store | Staging, content-addressed immutable store, SQLite state, journal, rollback | Trusted | [Used by the CLI and headless core](../cli/reference.md#theme-state-commands-cli-002-cli-006); includes [transaction](../../crates/glint-installer/tests/transaction.rs) and [rollback](../../crates/glint-installer/tests/rollback.rs) development tests |
| Permission engine | Per-package grants and authorization checks | Trusted | No |
| Local IPC server | Typed, versioned requests from the manager and CLI | Boundary | [Versioned daemon transport and CLI routing](../architecture/core-runtime.md#local-ipc), covered by [binary integration tests](../../apps/daemon/tests/ipc.rs); see B7 for what is not checked |
| Manager app (Tauri + UI SDK) | Gallery, install and permission dialogs, profile editor | Trusted UI that displays untrusted metadata | Scaffold only (MGR-001): Windows window with a read-only status page over IPC; no gallery, dialogs or editor yet |
| `glint` CLI | User and creator commands | Trusted, user-invoked | [Version, redacted diagnostics, status, safe mode and local theme operations](../cli/reference.md#commands); remote installs and other planned commands are distinguished in the reference |
| OS adapters | Appbars, layer-shell, overlays, wallpaper, audio, network, power, app launch, hotkeys | Trusted; act on the real desktop | No (appbar spike only) |

### Data-flow diagram

Dashed boxes are trust zones. Labels `B1` to `B10` are the trust boundaries
analysed in [STRIDE per boundary](#stride-per-boundary).

```mermaid
flowchart LR
  subgraph NET["Internet - untrusted"]
    REGIDX["Registries: glint-library and custom registry.json"]
    GITHOST["Independent Git hosts"]
    ARTHOST["Direct .glint artifact URLs"]
  end

  subgraph USERFS["User files - untrusted content"]
    GFILE[".glint files: download, drag and drop, double-click"]
    LDIR["Local theme directories"]
  end

  subgraph LOCAL["Other local processes"]
    SAMEUSER["Same-user processes"]
    OTHERUSER["Other users and low-integrity or sandboxed processes"]
  end

  subgraph CLIENTS["Glint clients - trusted, user session"]
    MGR["Manager app - Tauri webview"]
    CLI["glint CLI"]
  end

  subgraph CORE["Glint core process - trusted, user session, not elevated"]
    SRC["Source resolvers and registry client"]
    PKG["Package reader and staging"]
    SCH["Manifest parser - glint-schema"]
    INS["Installer, content-addressed store, SQLite, journal"]
    PERM["Permission engine and capability service"]
    IPC["Local IPC server"]
    BRIDGE["SDK bridge and asset origin handler"]
    HOST["Surface host and renderer supervisor"]
    ADP["OS adapters"]
  end

  subgraph RENDER["Theme renderers - untrusted code, webview sandbox"]
    R1["Trust group A: panel, launcher"]
    R2["Trust group B: control center"]
  end

  subgraph OS["Operating system and desktop shell"]
    SHELL["Appbar, layer-shell, overlays, wallpaper"]
    PROV["Audio, network, power, media, apps, workspaces"]
  end

  REGIDX -- "B6 index fetch" --> SRC
  GITHOST -- "B6 Git fetch" --> SRC
  ARTHOST -- "B6 artifact download" --> SRC
  GFILE -- "B1 import" --> PKG
  LDIR -- "B1 import" --> PKG
  SRC -- "B1 staged bytes" --> PKG
  PKG -- "B2 extraction" --> INS
  PKG -- "B3 glint.json" --> SCH
  SCH --> INS
  INS -- "B8 update candidate" --> PERM
  MGR -- "B7 IPC" --> IPC
  CLI -- "B7 IPC" --> IPC
  SAMEUSER -. "B7 same ACL" .-> IPC
  OTHERUSER -. "B7 must be refused" .-> IPC
  IPC --> INS
  IPC --> PERM
  INS -- "immutable assets" --> BRIDGE
  HOST --> R1
  HOST --> R2
  R1 -- "B4 SDK messages" --> BRIDGE
  R2 -- "B4 SDK messages" --> BRIDGE
  BRIDGE -- "B5 grant check" --> PERM
  PERM --> ADP
  ADP -- "B9 native calls" --> SHELL
  ADP -- "B9 native calls" --> PROV
  INS -. "B10 built by CI, dependencies" .-> HOST
```

B10 (build and release supply chain) covers how the Glint binaries themselves
are produced; it is drawn as a dashed edge because it is not a runtime flow.

### Trust boundaries

| ID | Boundary | Crosses from | Into | Design source |
|---|---|---|---|---|
| B1 | Package import | User files, staged downloads | Package reader | [Import behavior](../plan/04-themes/manifest-and-glint-package-spec.md#import-behavior) |
| B2 | Archive extraction | ZIP entries | Staging directory and package store | [Manifest validation rules](../plan/04-themes/manifest-and-glint-package-spec.md#manifest-validation-rules) |
| B3 | Manifest | `glint.json` text | Typed manifest used by installer, capability and surface code | [Example root manifest](../plan/04-themes/manifest-and-glint-package-spec.md#example-root-manifest) |
| B4 | Renderer and SDK bridge | Theme JS in a webview | Core bridge and asset origin | [Theme SDK access bridge](../plan/02-architecture/process-model-and-ipc.md#theme-sdk-access-bridge), [renderer isolation](../plan/02-architecture/renderer-and-state.md#renderer-isolation-and-asset-origin) |
| B5 | Capability grants | Package declarations and requests | Permission engine decisions | [User trust](../plan/02-architecture/capabilities-permissions-and-errors.md#user-trust) |
| B6 | Sources and registry fetch | Network hosts | Source resolvers and registry cache | [Git download approach](../plan/05-distribution/sources-and-download-strategies.md#git-download-approach) |
| B7 | Local IPC | Manager, CLI, any local process | Core IPC server | [IPC design](../plan/02-architecture/process-model-and-ipc.md#ipc-design) |
| B8 | Update path | New versions from any source | Installed store, grants and active profile | [Update lifecycle](../plan/05-distribution/installer-lifecycle-and-updates.md#update-lifecycle) |
| B9 | Native shell adapters | Core decisions driven by theme content | Real desktop: work area, z-order, input, OS settings | [Windows backend](../plan/03-platforms/windows-architecture.md), [Linux](../plan/03-platforms/linux-architecture.md), [macOS](../plan/03-platforms/macos-architecture.md) |
| B10 | Build and release supply chain | Dependencies, contributors, CI | Glint binaries and SDK packages | [Release checklist](../plan/06-engineering/testing-and-quality-gates.md#release-checklist) |

**MVP process note.** In the MVP, the daemon and shell share one process
(COR-001). Theme JavaScript still runs in the webview engine's own renderer
processes, so B4 is a process boundary on WebView2 and WKWebView. On
WebKitGTK the strength of that boundary depends on the distribution's
WebKitGTK build and sandbox settings, which is exactly what RND-008 must
decide. A renderer escape in the MVP lands next to the core's state and OS
access rather than in a separate low-privilege shell; COR-007 removes that
shared failure domain later.
The trade-off and the conditions for splitting are recorded in
[core runtime](../architecture/core-runtime.md#trust-trade-off-of-the-combined-process);
the shell crate has no storage or installer dependency, so even in one
process only the daemon can write profile and package state.

## Assets

| ID | Asset | Why it matters | Main boundaries |
|---|---|---|---|
| A1 | User files and app-private data (documents, browser profiles, SSH keys, Glint's own SQLite and config) | Theme code must never read or write the filesystem | B2, B4 |
| A2 | Sensitive desktop data: window titles, foreground app names, SSIDs, media metadata, calendar content, notification text | Readable through SDK providers; privacy controls apply (CAP-006) | B4, B5 |
| A3 | Desktop integrity and availability: work area, z-order, keyboard focus, taskbar, wallpaper, OS settings | A hostile or buggy theme can lock the user out of their own desktop | B9 |
| A4 | Permission grants and capability state | The authorization source of truth; tampering equals escalation | B5, B7, B8 |
| A5 | Installed package store and active profile, including known-good fallback and journal | Corruption breaks recovery and rollback | B2, B8 |
| A6 | Package provenance and identity (source, commit or digest, registry, signing status) | Basis for every trust decision and for honest UI badges | B1, B6, B8 |
| A7 | Credentials: private Git tokens in the OS credential manager, any future registry auth | Must never leave the credential store or enter an export | B6, B7 |
| A8 | Network identity and privacy: installed-theme list, IP address, request timing | Leaks to registries or theme authors profile the user | B4, B6 |
| A9 | User trust in Glint UI: permission dialogs, "official" badges, recovery controls | Spoofing them turns Glint into a phishing surface | B4, B9 |
| A10 | Machine resources: CPU, GPU, memory, battery, disk | Abuse makes Glint unusable as an always-on desktop app | B4, B6 |
| A11 | Glint binaries, SDK packages and release artifacts | A compromised build compromises every user | B10 |

## Actors

| ID | Actor | Capabilities assumed | Goal |
|---|---|---|---|
| ACT1 | Malicious theme author | Full control of a package's manifest, files and compiled JS/CSS; can publish anywhere, including a PR to `glint-library` or a custom registry | Read A1/A2, exfiltrate, run native code, phish (A9), persist, mine, lock the desktop |
| ACT2 | Compromised Git source or registry | Controls a repository, branch, tag, registry index or artifact host that users already trust; can rewrite history and serve different content per request | Push a malicious update to existing users (B8), impersonate a known package, downgrade |
| ACT3 | Network attacker | Observes or modifies traffic between Glint and registries or hosts; captive portals, hostile proxies | Tamper with indexes or downloads, learn the installed-theme list |
| ACT4 | Local unprivileged process | (a) Another OS user or a low-integrity / sandboxed process on the same machine; (b) any process running as the same user | (a) Drive the core over IPC, read another user's state, squat on IPC names. (b) Treated as equal to the user; see non-goals |
| ACT5 | Curious theme | A legitimate, granted theme that reads more than it needs, or two packages colluding | Collect A2 and send it out through any channel it can find |
| ACT6 | Supply-chain attacker | Compromises a crates.io or npm dependency, a GitHub Action, or a contributor account | Ship code inside Glint itself (A11) |

ACT1, ACT2 and ACT5 are the primary design adversaries: Glint's whole value
is running third-party themes, so "the theme is hostile" is the default
assumption, not an edge case.

## Hazard register

This is the list the SEC-001 ticket and the plan's
[security design review](../plan/04-themes/widgets-extensions-and-safe-execution.md#security-design-review)
name. Every hazard has a **primary owner** (the ticket that must deliver the
control) and supporting tickets. The **stop condition** is the observable
result that blocks a release or forces a redesign; none is waivable under a
"beta" label ([SECURITY.md](../../SECURITY.md)).

| ID | Hazard | Primary owner | Supporting tickets | Status | Stop condition |
|---|---|---|---|---|---|
| H01 | Theme JS reaches local files or native IPC | [RND-003](https://github.com/Astraive/Glint/issues/154) | RND-001, RND-002, RND-006, RND-008, CAP-004, COR-003 | Bridge **Implemented** and attacked in a real WebView2 ([`bridge_hostile.rs`](../../crates/glint-windows/tests/bridge_hostile.rs)); no product host yet | Any RND-006 fixture reaches an unallowed core method, a file, or a host object. If an engine cannot enforce origin and IPC isolation, untrusted JS moves to a sandboxed subprocess (RND-008); the bridge is never widened to keep a renderer choice |
| H02 | Archive path traversal and extraction escape | [PKG-001](https://github.com/Astraive/Glint/issues/73) | PKG-002, INS-003, QA-004 | Development reader and [archive limit tests](../../crates/glint-package/tests/security.rs); earlier SPK-007 prototype separate; release-gate verification pending | Any write outside the staging root, or any write at all before both validation passes succeed |
| H03 | Git history, symlink, submodule, hook and LFS tricks | [SRC-004](https://github.com/Astraive/Glint/issues/159) | SRC-002, SRC-003, SRC-006, INS-007 | Implemented | Fetching a source runs any program, initializes a submodule, follows a symlink out of the subpath, or installs content that would fail the archive rules |
| H04 | Remote script injection | [RND-002](https://github.com/Astraive/Glint/issues/153) | PKG-004, RND-001, RND-006, CRT-003 | Import scan **Implemented** (PKG-004: remote `<script src>`, stylesheets, CSS `@import`/`url()`/`image-set()`, JS imports and network APIs, `file://` and UNC references refused; [`references.rs`](../../crates/glint-package/tests/references.rs)); CSP and navigation policy **Implemented** (RND-002, [renderer policy](renderer-policy.md)), not yet in a product host | A packaged entrypoint loads or executes any byte not served from the package's own immutable assets |
| H05 | Manipulated registry metadata | [REG-001](https://github.com/Astraive/Glint/issues/132) | REG-003, REG-005, SEC-005, SCH-004, INS-004, MGR-005 | Index checks **Implemented** (REG-001, REG-003; rows B6.5 and B6.6); signing and the manager's badge Planned | Registry data alone (without the package's own validated `glint.json` and digest) changes what is installed, its identity, or a trust badge |
| H06 | Malicious CSS visual spoofing | [SEC-003](https://github.com/Astraive/Glint/issues/197) | MGR-004, RND-007, A11Y-004, DOC-002 | Planned | A theme can render a surface that Glint's own permission, recovery or install UI cannot be distinguished from, or any grant can be obtained through theme-rendered UI |
| H07 | Overlay phishing and lock-screen imitation | [SEC-003](https://github.com/Astraive/Glint/issues/197) | WIN-005, WIN-013, SRF-005, MAC-002, LNX-003 | Planned | A theme gets full-screen, always-on-top or keyboard-capturing UI without an explicit grant, or the recovery hotkey stops working while it is shown |
| H08 | Infinite render loops and CPU miners | [SEC-004](https://github.com/Astraive/Glint/issues/221) | RND-004, PERF-002, QA-006 | Partly implemented: crashes and hangs end in safe mode (RND-004); no limit on memory or processor time | A renderer can hold CPU or memory above budget without being throttled, suspended or killed, or a crash loop does not end in safe mode |
| H09 | API request floods | [SEC-004](https://github.com/Astraive/Glint/issues/221) | SDK-004, COR-004, RND-006 | Partly implemented: limits on size, rate, subscriptions and channels per page, tried in a real WebView2 ([`bridge_hostile.rs`](../../crates/glint-windows/tests/bridge_hostile.rs)) | Bridge calls, subscriptions or permission prompts from one renderer can starve the core, other surfaces or the OS adapter |
| H10 | Native integration abuse | [CAP-004](https://github.com/Astraive/Glint/issues/83) | CAP-003, CAP-006, SEC-003, SRF-005, WIN-011, MAC-005, LNX-008, LNX-009 | Planned | A theme triggers an OS-level change (power, launch, wallpaper, taskbar, system theme) without a matching grant, or an OS change cannot be reverted or reported exactly |
| H11 | Credentials or private data in exported packages and profiles | [PKG-005](https://github.com/Astraive/Glint/issues/129) | PRF-006, SRC-007, CLI-003 | Package export **Implemented** (PKG-005: an export is the installed archive byte for byte, without provenance, database or profile data; [`export.rs`](../../crates/glint-installer/tests/export.rs) searches it for local paths and user names); profile packages (PRF-006) **Implemented**: only values Glint knows are exported, without the wallpaper's path, monitors' hardware names and import paths ([`profile_export.rs`](../../crates/glint-installer/tests/profile_export.rs)) | An export, diagnostic bundle or profile package contains a token, a credential, a private path or user data the user did not choose to include |

The plan's general
[stop conditions for any deep integration](../plan/06-engineering/risks-feasibility-and-tradeoffs.md#stop-conditions-for-any-deep-integration)
also apply to every adapter: stop and redesign if a feature needs kernel or
root changes, disabling OS protections, injecting into other apps, breaking
OS update paths, unreviewed native theme binaries, or credentials collected
by a Glint-themed login screen.

## STRIDE per boundary

Each table lists the threats that matter for that boundary, not every cell
of STRIDE. Letters: **S**poofing, **T**ampering, **R**epudiation,
**I**nformation disclosure, **D**enial of service, **E**levation of
privilege.

### B1 Package import

Covers `.glint` files opened by drag and drop, double-click, file picker or
CLI, local theme directories, and bytes handed over by a source resolver.

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B1.1 | S | A non-ZIP file (executable, polyglot with a prepended EXE stub) named `.glint` | Identify by magic bytes `PK\x03\x04` at offset 0; open with a fixed archive offset so a shifted archive is refused | PKG-001 | Prototyped: SPK-007 fixtures `not_a_zip_text`, `polyglot_prepended_executable` in [`hostile_fixtures.rs`](../../spikes/package-security/tests/hostile_fixtures.rs) |
| B1.2 | T | The file changes between validation and staging (TOCTOU) | Copy into a Glint-owned staging file while hashing, then validate that copy; the spike's `FILE_SHARE_READ` lock is Windows-only | PKG-001, INS-003 | **Implemented for the development package reader**: input is copied and hashed before validation of the private copy ([`reader.rs`](../../crates/glint-package/src/reader.rs), [package security tests](../../crates/glint-package/tests/security.rs)). A file changed after the user reviewed it has another digest and is refused as `GLINT_INSTALL_NOT_AS_REVIEWED` ([`installed.rs`](../../crates/glint-core/tests/installed.rs)). This is not release-gate verification |
| B1.3 | T | Another local process swaps a junction or symlink into the staging parent | Staging under a Glint-owned directory with a restrictive ACL or mode; handle-relative creation (`openat`, `NtCreateFile` with a root handle, or `cap-std`) | INS-003, PKG-001, PKG-007 | **Implemented**: the installer stages only under `<data>/staging` resolved by `glint-storage` (`0700` on Unix; per-user `%LOCALAPPDATA%` ACL on Windows), refuses candidates staged anywhere else (`candidates_staged_elsewhere_are_refused` in [`transaction.rs`](../../crates/glint-installer/tests/transaction.rs)) and refuses a file, symlink or junction where a Glint-owned directory belongs (`ensure_dirs_refuses_*` in [`paths.rs`](../../crates/glint-storage/tests/paths.rs)). The staging root is opened once and everything below it is created and sealed relative to open directory handles (`cap-std`), so a link swapped in is refused and never written through; the staging path must still name the written directory at the end ([`staging.rs`](../../crates/glint-package/src/staging.rs) unit tests, [`staging_handles.rs`](../../crates/glint-package/tests/staging_handles.rs)). A process of the same user can still change files after that; see non-goals |
| B1.4 | E | Import activates a theme, or grants permissions, without the user seeing it | Import only installs; activation and grants need an explicit step showing author, origin, permissions and signing status | CLI-002, MGR-002, MGR-004 | Planned |
| B1.5 | T | Same `id` imported from a different origin silently replaces an installed package | Provenance per install; refuse silent same-ID overwrite; ask for explicit disambiguation | INS-004, SCH-004 | Partly **Implemented** (INS-004, against *Proposed* ADR 0006): every install records origin, source kind and location, registry, Git commit, local path, digest, signing status and install path, and is classified with `classify_install`; the same key from another origin (even with equal bytes) and the same version with other bytes are refused as `GLINT_INSTALL_IDENTITY_CONFLICT` with the installed release untouched (`rows_05_and_07_*`, `row_06_*`, `row_04_*` in [`provenance.rs`](../../crates/glint-installer/tests/provenance.rs)). The explicit "replace origin" decision and its UI are Planned |
| B1.6 | E | A local theme directory triggers a build or runs `npm` scripts | Consumer import never builds; directories go through the same validation as archives. `glint theme dev` is a creator tool that runs the author's own toolchain and is documented as such | SRC-001, CRT-005 | Planned |
| B1.7 | D | Huge or slow input (multi-GB file, network share that stalls) | Size checked before parsing (256 MiB default); bounded, cancellable reads | PKG-001 | Prototyped: `archive_file_too_large` |

### B2 Archive extraction

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B2.1 | T, E | `../`, absolute, drive, UNC, device-namespace or verbatim paths write outside staging | Reject (never rewrite) unsafe names with host-independent rules; never use the `zip` crate's `enclosed_name`, `mangled_name` or `extract` helpers | PKG-001, PKG-002 | Prototyped: traversal, absolute, UNC and device fixtures; crate behaviour pinned in [`zip_crate_behaviour.rs`](../../spikes/package-security/tests/zip_crate_behaviour.rs) |
| B2.2 | T, E | Symlinks, hardlinks or device entries, including symlink bits hidden on MS-DOS host entries | Read raw external attributes; only regular files and directories; forbid unknown extra fields (PKWARE Unix `0x000d`, ASi Unix `0x756e`, Unicode Path `0x7075`) in the central and the local headers | PKG-001, PKG-008 | **Implemented**: `symlink_bits_on_dos_host` and `unicode_path_extra_field` in [`security.rs`](../../crates/glint-package/tests/security.rs), `hardlink_encodings_are_refused` in [`zip_edge_cases.rs`](../../crates/glint-package/tests/zip_edge_cases.rs) |
| B2.3 | T | Duplicate names, case-fold collisions, file-versus-directory clashes and local/central header disagreement make different tools see different files | Reject exact and case-folded duplicates; ASCII-only names, with no opt-out; check header consistency and overlapping entries | PKG-001, PKG-008 | **Implemented**: `case_fold_manifest_shadow`, `local_and_central_names_differ`, `overlapping_entries_share_data`, `unicode_names_are_refused_before_any_collision_check` |
| B2.4 | D | Compression bombs, understated sizes, too many entries, deep trees | Limits on archive size, entry count (checked on the EOCD before the crate parses), per-file and total size, ratio, depth and path length; bounded inflate that compares actual and declared size | PKG-001 | Prototyped: [recommended `PackageLimits`](../research/spikes/package-security.md#recommended-packagelimits-defaults) and 10 bomb fixtures |
| B2.5 | E | Executables or scripts in the package are run later by something | Reject executable extensions and magic (`MZ`, ELF, Mach-O, `#!`); nothing in Glint ever executes package files; SVG images must be inert (no script, `foreignObject`, event handlers, `javascript:` or entity declarations) | PKG-001, PKG-004 | **Implemented**: `pe_magic_disguised_as_png`, `script_extension`, `shell_script_extension` in [`security.rs`](../../crates/glint-package/tests/security.rs); `missing_entrypoint_remote_script_and_executables_have_distinct_codes`, `svg_script`, `install_script_field` in [`references.rs`](../../crates/glint-package/tests/references.rs). `.wasm` is refused; font hinting programs remain open (spike gap 9) |
| B2.6 | T | Paths valid in the archive exceed Windows `MAX_PATH` once joined to the staging root | Long-path-aware APIs or a combined length cap with a typed error | PKG-001, INS-003, INS-010, PKG-007 | **Implemented**: a full path of more than 520 bytes in staging or in the store is refused before extraction (`GLINT_PACKAGE_PATH_TOO_LONG`, `GLINT_INSTALL_PATH_TOO_LONG`), tested one byte under and over the limit on Windows, Linux and macOS ([`long_paths.rs`](../../crates/glint-installer/tests/long_paths.rs)); below it, store entries longer than 260 characters install and remove through the Rust standard library's long-path handling (`installs_store_entries_longer_than_max_path` in [`transaction.rs`](../../crates/glint-installer/tests/transaction.rs)). The database opens through its extended-length path up to 1032 bytes; a longer one is refused with `GLINT_STORAGE_DATABASE` and its length before SQLite is called, and no other directory is used ([`long_paths.rs`](../../crates/glint-storage/tests/long_paths.rs)) |
| B2.7 | T | Unexercised ZIP features: data descriptors, ZIP64, comments, trailing data, multiple EOCDs | Refuse each explicitly with its own code | PKG-001, PKG-002, PKG-008 | **Implemented**: every one is refused ([`zip_edge_cases.rs`](../../crates/glint-package/tests/zip_edge_cases.rs)) |
| B2.8 | T | Installed files modified after install | Content-addressed immutable store; assets served from the store by digest; hash check at boot | INS-003, COR-005, RND-001 | Partly **Implemented**: entries live at `store/<sha256>` and are immutable as a whole, archive and record included (modes `0555`/`0444` on Unix, an inheritable deny entry on Windows; `extracted_tree_is_immutable`, `a_sealed_entry_is_immutable_until_it_is_unsealed`), appear by one rename from staging and are only replaced when they are damaged and the same release is installed again (`reinstalling_repairs_a_damaged_entry_and_keeps_its_references`); re-indexing after database loss re-hashes each archive and discards entries that do not match their address (`a_tampered_store_entry_is_not_reindexed` in [`transaction.rs`](../../crates/glint-installer/tests/transaction.rs)). `glint-renderer` checks a file against the archive before each answer (`a_changed_file_is_never_served` in [`asset_origin.rs`](../../crates/glint-renderer/tests/asset_origin.rs)), and boot checks the active releases (COR-005). A same-user process can still lift the permissions and edit the store; see non-goals |
| B2.9 | T, E | A file association, link or shortcut starts Glint with a hostile argument | Three exact forms, everything else refused before a core starts; one link, which only opens the manager; the running core checks the request like any other; no argument is run or passed on | COR-012 | **Implemented**: `only_three_exact_intents_are_accepted` in [`second_launch_handoff.rs`](../../crates/glint-core/tests/second_launch_handoff.rs), `a_hostile_argument_is_refused_before_anything_starts` in [`handoff.rs`](../../apps/daemon/tests/handoff.rs). An import from a launch is not reviewed first, and never activates |

### B3 Manifest

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B3.1 | T | Parser differentials: duplicate keys, unknown or security-sensitive fields ignored by one consumer | Strict parser: duplicate keys refused, unknown fields refused at every defined object, one `schemaVersion` | SCH-001 | **Implemented**: `duplicate_keys_are_rejected`, `unknown_top_level_field_is_rejected`, `unknown_security_sensitive_nested_fields_are_rejected` in [`crates/glint-schema/tests/manifest.rs`](../../crates/glint-schema/tests/manifest.rs) |
| B3.2 | T | Rust parser and TypeScript tooling (creator CLI, manager) disagree | Shared fixture corpus with Rust and TypeScript parity | SCH-002 | Planned |
| B3.3 | T, E | Manifest paths that escape the package or name devices | Relative `/`-separated paths only; no `..`, `\`, `:`, reserved characters or device names; surface entries must be HTML | SCH-001 | **Implemented** (syntax): `unsafe_package_paths_are_rejected`, `surface_entry_must_be_html`. **Implemented** (existence, PKG-004): every token, asset, layout and surface entrypoint must be a file in the archive, and surfaces pass `glint-surfaces` validation (`GLINT_PACKAGE_INVALID_SURFACE`): `missing_surface_entrypoint`, `surface_entrypoint_is_a_directory`, `file_url_entrypoint`, `surface_placement_kind_not_allowed` in [`references.rs`](../../crates/glint-package/tests/references.rs) |
| B3.4 | D | Oversized or deeply nested manifest | 1 MiB limit; per-field length limits; JSON nesting bounded by `serde_json`'s recursion limit | SCH-001 | **Implemented**: `oversized_manifest_is_rejected`, `malformed_json_and_non_object_root_are_rejected` |
| B3.5 | E | Unknown capability IDs slip past checks | Parser accepts only `<namespace>.<name>` IDs in five known namespaces, no duplicates, not both required and optional. Every consumer also checks the frozen v1 **registry of known IDs** (`glint_platform::registry`) and refuses unknown ones | SCH-001, CAP-005, CAP-003 | **Implemented**: syntax in SCH-001 (`invalid_capabilities_are_rejected`); the frozen v1 registry in `glint-platform` (CAP-005, [spec](../spec/capabilities-v1.md)) is the package reader's accepted set, and unknown IDs are refused fail closed (`unknown_surface_capability`, `unregistered_plan_alias_capability`, `every_known_capability_is_accepted_by_schema_and_reader`); `tests/registry.rs` pins the list |
| B3.6 | S | Misleading metadata: author "Glint Team", homoglyph names, a name that copies an official theme | Display identity from provenance, not from `author`; define what `official` means; do not show "verified" until signing exists | SCH-004, MGR-004, MGR-005, MGR-013, SEC-005 | **Partial** (MGR-004, MGR-013): the manager calls nothing verified, warns about names with "official", "Glint" or "verified", and marks a registry as Glint's own by its configured address only (`RegistryConfig::is_bundled`). Everything downloaded from elsewhere is called an external source. Look-alike letters are not detected, and nothing proves an author before SEC-005 |
| B3.7 | T | `$schema` or URL fields cause network fetches | `$schema` is accepted as an editor hint and never dereferenced; `author.url` is display-only | SCH-001 | **Implemented** for `$schema` (documented in [`lib.rs`](../../crates/glint-schema/src/lib.rs)); display rules Planned (MGR-004) |
| B3.8 | E | Future fields (`integrations`, `variants`, `dependencies`) add permissions sideways | Rejected in v1; when added, variants cannot add permissions and integrations are requests that trusted adapters apply after approval | SCH-001, SCH-005, PRF-008 | **Implemented** (rejection in v1); variant rules Planned |

### B4 Renderer and SDK bridge

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B4.1 | E | Theme JS calls core methods it was not granted, or reaches host objects | Small allow-listed, typed, versioned message protocol; no host objects; core re-checks every call against current grants, capabilities, surface identity and rate limits | RND-003, SDK-001 | Prototyped: SPK-001 disables host objects and accepts only fixed strings from the bundled origin ([policy table](../research/spikes/windows-appbar.md#policy-applied-to-both-webviews)). Bridge **Implemented** in `glint-renderer`: every request is checked for token, declaration, consent and capability ([`bridge_security.rs`](../../crates/glint-renderer/tests/bridge_security.rs)). RND-006 repeats this from a hostile page in a real WebView2 ([`bridge_hostile.rs`](../../crates/glint-windows/tests/bridge_hostile.rs)). The preview uses it with made-up data; the Windows host has no other way in ([`live_core.rs`](../../crates/glint-windows/tests/live_core.rs)) |
| B4.2 | S | A frame or another renderer impersonates a surface, or replays a token after unload or revocation | Short-lived token per package version and surface instance; check message source origin; rotate on unload, update and revocation | RND-003, RND-006 | Token **Implemented** in `glint-renderer`: random, per page, five minutes, replaced while the page lives and refused after unload or a changed release ([`bridge_security.rs`](../../crates/glint-renderer/tests/bridge_security.rs)). Checking the source of a message is the adapter's; SPK-001 did it. A leaked and an old token are refused in a real WebView2 ([`bridge_hostile.rs`](../../crates/glint-windows/tests/bridge_hostile.rs)), and one of another frame in the preview. The Windows host takes messages only from the top document of its own origin ([`surface_host.rs`](../../crates/glint-windows/tests/surface_host.rs)) |
| B4.3 | E, I | Loading remote script, `eval`, navigation to other origins, new windows, `file://` | Strict CSP sent as a response header (`default-src 'none'`, `script-src 'self'`, `connect-src 'none'`, `frame-src 'none'`); cancel navigations and refuse the request in the resource handler as a second layer; handle `NewWindowRequested`; deny all webview permission requests | RND-002, WIN-004, MAC-002, LNX-003 | Policy **Implemented** in `glint-renderer` and tested inside a real WebView2 ([`webview_policy.rs`](../../crates/glint-windows/tests/webview_policy.rs)), WebKitGTK and WKWebView, all on hosted runners; per engine and with the gaps in [renderer policy](renderer-policy.md). The Windows host applies it to every page ([`surface_host.rs`](../../crates/glint-windows/tests/surface_host.rs)). A page can save no file: the CSP's sandbox and the host's download handler each stop it alone |
| B4.4 | I | Asset handler serves files outside the package (path tricks, other packages, store internals) | Per-package origin; path-normalized handler that serves only validated immutable assets of that package version, from memory or the store | RND-001 | **Implemented** in `glint-renderer`: files of one verified release by exact name, digest checked before each answer ([`asset_origin.rs`](../../crates/glint-renderer/tests/asset_origin.rs), [renderer policy](renderer-policy.md#the-asset-origin)). The Windows host shows every page through it |
| B4.5 | I | Exfiltration channels CSP does not cover: external-link hand-off to the default browser, app launch with a URL or arguments, WebRTC ICE/STUN, DNS prefetch and preconnect | No external-link hand-off by default (or a trusted confirmation that shows the full URL); app launch only by enumerated app ID with no theme-supplied arguments; disable WebRTC and prefetch where the engine allows; RND-006 must test each channel | RND-002, RND-006, WIN-011 | Controls **Implemented** in `glint-renderer` for a Windows host (RND-009): no link opens a browser, the bridge has no request that starts a program, and WebRTC, prefetch and preconnect are off by headers, a host script and WebView2's arguments. Each channel has a fixture with listeners of its own in a real WebView2 ([`exfiltration_channels.rs`](../../crates/glint-windows/tests/exfiltration_channels.rs), [what stops what](renderer-policy.md#ways-out-that-are-no-fetch)). WebKitGTK and WKWebView are not tried and go to RND-008; app launch by ID is WIN-011 |
| B4.6 | I | Themes read each other's storage (localStorage, IndexedDB, cookies, cache) through a shared webview profile | One webview profile or partition per trust group; `theme.storage` namespaced to package ID through the core | RND-005, SDK-005, [RND-011](https://github.com/Astraive/Glint/issues/238) | `theme.storage` **Implemented** in `glint-renderer`, keyed by the package ID of the page; the webview partition is Planned. SPK-001 used a single spike profile; this did not verify product partitioning |
| B4.7 | E | Webview engine vulnerability escapes the renderer sandbox | Keep the engine patched (Evergreen WebView2; supported WebKitGTK versions); in the MVP a full escape reaches the core process; later split (COR-007); fall back to a sandboxed subprocess where the engine is weak (RND-008) | RND-008, RND-010, COR-007, REL-003 | [Version floor](webview-runtimes.md) **Implemented** on Windows: an older engine shows the bundled default theme only. Decided but unused on Linux, not decided on macOS. The rest Planned |
| B4.8 | D | Render loops, memory growth, crash loops | Per-renderer timeouts, memory limits, crash counters, safe mode, suspension of hidden surfaces | SEC-004, RND-004, PERF-002 | Partly **implemented** (RND-004): crashes are counted per surface, restarts wait longer each time, and the fifth in a row is safe mode ([`supervisor.rs`](../../crates/glint-renderer/tests/supervisor.rs), [`renderer_crash.rs`](../../crates/glint-core/tests/renderer_crash.rs)); the preview also notices a page that hangs. Limits on memory and processor time need a native host (SEC-004) |
| B4.9 | S | Safe preview leaks real data or performs real actions | Preview host with mock data and no native actions | RND-007, SDK-003 | **Implemented** (RND-007): made-up readings, a database in a temporary folder and no adapter in the crate; actions are refused by default ([`preview_isolation.rs`](../../crates/glint-preview/tests/preview_isolation.rs)). Whoever knows the random address can use the preview, on this computer only |
| B4.10 | R | No record of which package performed which action | Trace ID with package, surface, capability and error code on every bridge call; redacted by default | COR-003, CLI-003 | Planned |

### B5 Capability grants

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B5.1 | E | Declaring a capability is treated as having it | Declarations never grant; runtime enforcement by the permission engine | CAP-003, CAP-004 | Partly **Implemented**: the CAP-003 activation gate checks every declared capability against host availability and never treats a declaration as available (`crates/glint-platform/tests/capability_gate.rs`, mock adapter only); grant enforcement (CAP-004) Planned |
| B5.2 | S, E | A package inherits another package's grants by reusing its `id` | Grants bound to package identity **and** provenance (origin, digest) plus version and profile, not to `id` alone | CAP-004, SCH-004, INS-004 | Planned |
| B5.3 | E | Privilege expansion through update, variant, profile override or widget bundling | Re-request on any expansion with a permission diff; variants cannot add permissions; overrides never import executable source | INS-008, MGR-006, SCH-005, PRF-008, PRF-001 | Planned |
| B5.4 | I | Read grants expose more than needed (SSID, window titles, calendar, notification text) | Separate read data from actions; filter event payloads per grant; privacy controls | CAP-006 | Planned |
| B5.5 | E | Confused deputy: OS permissions granted to Glint (macOS Accessibility and Automation, Linux portals) become available to every theme | Each OS-level permission is mapped to a Glint grant and checked per package; Glint's own OS permission is never a theme permission | CAP-004, MAC-005, CAP-007 | Planned |
| B5.6 | E | Unknown capability or namespace silently allowed | Frozen v1 namespace registry; unknown IDs fail closed (warn or reject, never grant) | CAP-005, CAP-003 | **Implemented** (CAP-005, [ADR 0009](../adr/0009-frozen-v1-capability-registry.md) Accepted): frozen v1 registry; unregistered IDs are refused by the package reader, make an adapter report fail (`an_adapter_cannot_introduce_an_unregistered_capability`), are `unknown-capability` in snapshot lookups (`unknown_ids_are_unknown_capability_at_runtime`) and refuse activation even when optional (`the_activation_gate_refuses_unknown_ids_even_when_optional`). Registered but unadvertised IDs stay `unknown-capability`, blocking when required and disabled when optional (CAP-003). Grants are CAP-004's |
| B5.7 | D, S | Prompt flooding or consent fatigue pushes the user to "allow all" | Grants asked at install or activation in trusted manager UI; rate-limit runtime requests; no "allow all" | MGR-004, SEC-004 | Planned |
| B5.8 | E | Revocation does not take effect until restart | Revocation event tears down subscriptions and rotates bridge tokens immediately | CAP-004, RND-003 | Partly **implemented**: `Bridge::set_grants` ends what a page may no longer read and the next request is refused; nothing calls it from a revocation yet |

### B6 Sources and registry fetch

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B6.1 | S, T | Plain HTTP, `file:`, `ssh:`, `ext::` or option-like URLs (leading `-`) reach a fetcher | HTTPS only for remote sources; strict parser for `registry/name[@version]`, Git URL `#ref:subpath`, local paths and artifact URLs; never pass a URL to a shell | SRC-002 | **Implemented** (parser): `dangerous_schemes_are_rejected`, `ssh_tricks_are_rejected`, `credentials_are_rejected`, `local_and_ip_hosts_are_rejected` in [`crates/glint-sources/tests/url_parse.rs`](../../crates/glint-sources/tests/url_parse.rs); the CLI reads its path arguments with it, so such a source or a network path is refused before anything is opened (`dangerous_sources_are_refused_before_anything_is_opened`). The HTTPS client holds every redirect to the same rules (`redirects_stay_on_public_https` in [`artifact.rs`](../../crates/glint-sources/tests/artifact.rs)) and refuses names that resolve to a loopback, private or link-local address, unless the user's own proxy looks them up (unit tests in [`http.rs`](../../crates/glint-sources/src/http.rs)) |
| B6.2 | T | Network attacker or compromised host alters a download | TLS with platform certificate validation; streaming SHA-256; optional `sha256` and registry `integrity` verified before unpacking; pinned commit SHA for Git | SRC-005, SRC-003, REG-001 | **Implemented** for `.glint` links and registries: certificates are checked with the system's trust ([ADR 0018](../adr/0018-ureq-and-rustls-for-https.md)), the SHA-256 is compared before the archive is opened, and the reader hashes its own copy again ([`artifact.rs`](../../crates/glint-sources/tests/artifact.rs), [`cli_registry.rs`](../../apps/cli/tests/cli_registry.rs)). Without `--sha256` a link is only as good as its server. **Implemented** for Git: a name is resolved to a commit, every object is checked against its ID with SHA-1 collision detection, and the server cannot send another commit instead (`a_hostile_server_gets_an_error_not_a_theme` in [`git_security.rs`](../../crates/glint-sources/tests/git_security.rs)) |
| B6.3 | E | Git fetch runs code: hooks, submodules, filters, LFS smudge, `core.*` config | Use an in-process Git implementation or a locked-down invocation; never run hooks or init submodules; LFS resolved deliberately or rejected | SRC-004, SRC-003 | **Implemented**: the client in `glint-sources` has no working tree, reads no configuration and starts no program ([ADR 0021](../adr/0021-git-client-without-git.md)); submodules and LFS pointers are refused with their own codes (`submodules_links_and_lfs_pointers_are_refused_by_name`, `nothing_in_a_repository_is_run` in [`git_security.rs`](../../crates/glint-sources/tests/git_security.rs)) |
| B6.4 | T | Checked-out tree contains symlinks out of the subpath, case collisions or hostile names | Treat every Git tree like an archive: build a canonical package and run the PKG-001/PKG-004 rules on it (one pipeline for every source) | INS-007, SRC-004, PKG-003 | **Implemented**: names are checked before anything is written, links are refused wherever they lead, and the files are packed and read like any other package (`hostile_names_never_reach_the_disk`, [`source_agnostic.rs`](../../crates/glint-installer/tests/source_agnostic.rs)) |
| B6.5 | S | Registry index lies: wrong path, wrong version, an `id` belonging to someone else | Index is not runtime truth: the installed package's own `glint.json` and digest must validate and match; provenance recorded; registries distinguished from direct sources | REG-001, REG-003, INS-004 | **Implemented**: a listed archive with another digest, ID or version is refused before installation (`a_registry_that_lies_about_a_theme_installs_nothing` in [`cli_registry.rs`](../../apps/cli/tests/cli_registry.rs)); a repository with only a `glint.json` is never taken for a registry ([`classify.rs`](../../crates/glint-registry/tests/classify.rs)) |
| B6.6 | S | Third-party registry or repo impersonates the official library | Bundled official registry config is read-only; "official" shown only for packages from that registry; until signing exists, UI says "unsigned" | REG-002, REG-005, MGR-005, SEC-005 | Partly **Implemented**: `official` can only be changed in the user's own `config.toml`, never by a package or `glint registry add`; every listed theme carries the name of its registry, and an installed one its address as origin. The manager's badge is Planned (MGR-005) |
| B6.7 | T | Rollback or freeze: a source serves an older vulnerable version or a stale index forever | Version monotonicity per installed lineage; index TTL; signing and revocation design | SEC-005, INS-008, REG-001, [SEC-008](https://github.com/Astraive/Glint/issues/240) | An index older than its TTL is asked for again, and one that cannot be refreshed is shown as stale with its age. The rest is Planned (signing design in *Proposed* [ADR 0020](../adr/0020-package-and-registry-signing.md); revocation delivery tracked by SEC-008) |
| B6.8 | I | Registries learn the installed-theme list or user identity | Request only needed metadata and downloads; no installed list; offline mode | SRC-007 | **Implemented**: each source is asked about its own theme only, and `network.offline` asks nobody (`an_update_check_asks_every_kind_of_source` and `the_offline_mode_asks_nobody` in [`cli_registry.rs`](../../apps/cli/tests/cli_registry.rs), [`privacy.rs`](../../crates/glint-sources/tests/privacy.rs)). The server still sees the address of the computer |
| B6.9 | I | Private Git credentials stored in config, logs or exports | System credential manager only; never embedded in `.glint` exports | SRC-007, PKG-005 | **Implemented**: read from the system credential manager when a server asks, sent to that host only, and never stored or printed (`a_private_repository_needs_a_sign_in_that_goes_nowhere_else` in [`git_source.rs`](../../crates/glint-sources/tests/git_source.rs)) |
| B6.10 | D | Huge indexes, slow hosts, full clones of a multi-GB library | Index-first, bounded sizes and timeouts, sparse or partial fetch, cache with locks and cleanup | REG-001, REG-004, SRC-006, SPK-011 | **Implemented** for registries and links: one file per request, with a size limit that also holds for a body of unknown length, timeouts, and a cache replaced in one step ([`registry.rs`](../../crates/glint-registry/tests/registry.rs), [`artifact.rs`](../../crates/glint-sources/tests/artifact.rs)). Git downloads the files of one directory at depth one, within limits on the pack, each object, all of them and the files and directories they unfold to ([`git_security.rs`](../../crates/glint-sources/tests/git_security.rs)), into a cache with a lock per repository that is cleaned up ([`cache.rs`](../../crates/glint-sources/tests/cache.rs)) |

### B7 Local IPC

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B7.1 | S, E | Another OS user, a remote client, or a low-integrity or AppContainer process connects to the core | Windows: named pipe with an explicit DACL for the current user SID only, `PIPE_REJECT_REMOTE_CLIENTS`, default medium integrity label kept, client token checked. Unix: socket in a per-user `0700` runtime directory, peer credentials checked | SEC-002, COR-003 | **Implemented** (COR-003, SEC-002): on Windows the pipe is owned by the user running the core, its protected DACL has one entry for that user's SID, an integrity label refuses reads and writes from below medium, and `PIPE_REJECT_REMOTE_CLIENTS` is set; the Unix socket is `0600` in the `0700` data root. The server also refuses a client whose token or peer credentials name another user before acting on its first frame, or whose user it cannot tell. Tests in [`access_control.rs`](../../crates/glint-ipc/tests/access_control.rs), run on hosted runners with a second account: `another_user_is_refused` (Windows: a second local account; Linux and macOS: `nobody`, stopped by the file permissions, and root, stopped by the server's check), `a_sandboxed_process_of_the_same_user_is_refused` (Windows, low integrity), and `a_client_acting_as_another_user_is_refused` in [`stream.rs`](../../crates/glint-ipc/src/stream.rs). On Windows a standard account without `SeImpersonatePrivilege` is also served by its own core. **Not run:** AppContainer clients, remote clients, a core and client of one user at different elevation, and any check on Windows 11 or other real hardware |
| B7.2 | S | Pipe or socket name squatting by a process that starts first | Create the first instance exclusively (`FILE_FLAG_FIRST_PIPE_INSTANCE`); clients verify the server's owner before sending | SEC-002, COR-002 | **Implemented** (COR-003, SEC-002): first-instance creation (a squatted name makes the core refuse to start, `GLINT_IPC_ENDPOINT_IN_USE`), a random pipe name per start recorded in the user-only `<data>/ipc.endpoint`, clients that refuse records naming anything but a Glint endpoint (`records_naming_foreign_endpoints_are_refused`), and clients that check who owns the pipe or listens on the socket before they send anything (`another_users_server_is_refused` in [`access_control.rs`](../../crates/glint-ipc/tests/access_control.rs), run with a second account on hosted runners). A process of the same user can still serve a pipe of its own |
| B7.3 | T, E | Arbitrary command names or shell invocations through IPC | Typed, versioned enum of requests; no generic "run" or path-taking execution | COR-003, CLI-006 | **Implemented** (COR-003): a closed `GlintRequest` set (reads and `shutdown`), anything else refused as `GLINT_IPC_UNKNOWN_REQUEST`: `unknown_request_types_are_refused_not_executed` in [`codec.rs`](../../crates/glint-ipc/tests/codec.rs), `reconnecting_restores_the_snapshot_and_unknown_requests_are_refused` in [`ipc.rs`](../../apps/daemon/tests/ipc.rs). CLI-006 adds typed theme operations (`theme-list`, `theme-import`, `theme-use`, `theme-remove`, `theme-export`, `safe-mode`), each a variant with typed fields, still no generic command. `theme-review` (MGR-004) reads a package or an installed release and changes nothing, `theme-pin` (INS-009) keeps a release, and `theme-import` can name the digest the user reviewed, so another package in its place is refused (`a_package_is_reviewed_installed_kept_and_removed_over_ipc` in [`installed.rs`](../../crates/glint-core/tests/installed.rs)). `profile-list`, `profile-create`, `profile-set-surface` and `profile-use` (PRF-004) take a profile ID, a surface ID and a theme reference, never a path; `permission-revoke` (CLI-004) can only take a grant away, and no request grants one ([`profile_mix.rs`](../../apps/cli/tests/profile_mix.rs)); a host without state refuses them (`operations_are_refused_by_a_host_without_state` in [`loopback.rs`](../../crates/glint-ipc/tests/loopback.rs)). `manager-open` (COR-012) starts the manager from the core's own directory without arguments; the request names no program |
| B7.4 | E | Theme webviews reach the IPC or the manager's Tauri commands | Theme content is never loaded in the manager's privileged webview; previews use the restricted preview host; renderers talk only to the bridge | RND-007, MGR-001, MGR-003 | **Partial** (MGR-001, [ADR 0011](../adr/0011-manager-ui-stack-tauri-react-ui-sdk.md)): the manager window loads only its embedded assets (no dev server or remote URL; `on_navigation` cancels anything but the app origin, `is_app_origin` tested in [`navigation.rs`](../../apps/desktop/src-tauri/src/navigation.rs)); CSP `default-src 'none'`, `'self'` for script, style, image and font, `connect-src` only Tauri's IPC origin, `object-src`/`frame-src`/`worker-src 'none'`; prototype freezing on; asset protocol off; only the commands in [`commands.rs`](../../apps/desktop/src-tauri/src/commands.rs) listed in the app manifest and granted to the `main` window for local content only in [`capabilities/main.json`](../../apps/desktop/src-tauri/capabilities/main.json), with no Tauri core permission. Verified on the Windows 11 host by launching the window against a running and a stopped core. The grants and the CSP are pinned by [`webview_privileges.rs`](../../apps/desktop/src-tauri/tests/webview_privileges.rs) (SEC-002): only the `main` window's own pages get commands. The theme commands take a digest or the number of a file the user dropped, opened or chose; the page never names a path and cannot start a program. The profile and settings commands (PRF-004, MGR-009) take IDs or nothing; `save_report` writes one new file into the downloads folder and `core_stop` only asks the core to shut down. MGR-012 tries the allow-list at runtime on the shipped capability file: unlisted commands, Tauri plugin commands, foreign origins and another window are refused, and a command without a case fails CI ([`security_allowlist.rs`](../../apps/desktop/src-tauri/tests/security_allowlist.rs), [`security-allowlist.test.ts`](../../apps/desktop/test/security-allowlist.test.ts)). `window.open` and `target=_blank` open nothing. Refusals carry `GLINT_DESKTOP_*` codes and are logged by origin only. [`window.mjs`](../../apps/desktop/e2e/window.mjs) repeats this in the real WebView2 window on hosted Windows. A webview's sandboxed low-integrity processes cannot open the core's pipe (B7.1). The Preview page (MGR-003) shows themes in a second window with another label, browser process and profile, which may call no command and goes nowhere but its preview (`check_stage` in [`navigation.rs`](../../apps/desktop/src-tauri/src/navigation.rs)); [`window.mjs`](../../apps/desktop/e2e/window.mjs) asks for a command from its stage and from a theme there. What a registry or a package says is shown as text, and its preview pictures are decoded in the manager's process with limits and drawn again as PNG, so the webview gets no file from outside and asks no server (MGR-013: [`picture.rs`](../../apps/desktop/src-tauri/src/picture.rs), [`registry-metadata-hostile.test.tsx`](../../apps/desktop/test/registry-metadata-hostile.test.tsx) and [`window.mjs`](../../apps/desktop/e2e/window.mjs)). No external link opens at all; addresses are text |
| B7.5 | D | Oversized messages, slow clients, subscription storms | Bounded frames and queues, timeouts, coalescing with sequence IDs and snapshots | COR-003, COR-004, COR-009 | **Partial** (COR-003, COR-009): 64 KiB request and 1 MiB response frames checked before the body is read, 32 connections of which 8 per client process, 256 queued deltas per subscriber with a resync snapshot on overflow, client deadlines (`an_oversized_frame_is_refused_and_the_connection_closed`, `a_lagging_subscriber_is_resynced_instead_of_buffering_without_bound`, `connections_over_the_limit_are_refused_as_busy`, `a_slow_answer_times_out_and_poisons_the_connection`). The server drops clients that stall inside a frame, stay silent or stop reading, and counts refused and timed-out connections without their content (tests in [`server_deadlines.rs`](../../crates/glint-ipc/tests/server_deadlines.rs)). **Gap:** several processes of the same user can still fill the pool together; event coalescing on the wire is COR-004 |
| B7.6 | I | Diagnostics (`glint doctor`, `status`) leak SSIDs, paths or tokens | Redaction by default | CLI-003 | **Implemented** (CLI-003, [`redact.rs`](../../crates/glint-diagnostics/src/redact.rs)): SSIDs, window titles, tokens, environment variables and package contents are never collected; the user name, home and Glint paths and the computer name are replaced by placeholders in JSON, text and the `-o` support bundle; `--include-sensitive` needs `--yes` or a terminal answer (`GLINT_CLI_CONFIRMATION_REQUIRED`). The Wayland probe names only protocols from a fixed list and never the socket (`doctor_does_not_export_an_unrecognized_desktop_hint`). Tests in [`doctor.rs`](../../apps/cli/tests/doctor.rs) use a synthetic user, host, home and token and scan every output. **Gap:** values shorter than three characters are not replaced (reported in `privacy.notRedacted`); a user name that also appears in a theme ID or message is replaced there too; core warning messages are redacted by substring, not by structure. The manager reads and saves the same findings and never the sensitive ones (MGR-009): `Bridge::system_report` and `save_report` in [`bridge.rs`](../../apps/desktop/src-tauri/src/bridge.rs) |
| B7.7 | T, D | A second core process (double launch, autostart race) opens the same database and package store, or a crash leaves a stale lock that blocks every later start | Per-user single-instance lock under the data root, taken before the database is opened and released by the OS on any exit; the second launch reports the running instance instead of opening state; the owner record is replaced after a crash | COR-002 | **Implemented**: `a_second_runtime_stops_before_opening_the_database`, `another_process_holding_the_lock_blocks_this_one_until_it_releases`, `a_crashed_owner_never_leaves_a_stale_lock` in [`single_instance.rs`](../../crates/glint-core/tests/single_instance.rs); `a_second_launch_names_the_running_instance_and_leaves_it_alone`, `a_killed_instance_leaves_no_stale_lock_and_a_healthy_database` in [`process.rs`](../../apps/daemon/tests/process.rs). The second launch now reaches the running instance over IPC (`ipc=<state>`, COR-003). The CLI never opens the installer behind a running core (CLI-006): it routes through IPC, and a core that holds the instance lock without serving IPC is exit 6 with nothing changed (`a_core_that_holds_the_lock_without_ipc_is_exit_6_and_nothing_changes` in [`ipc_client.rs`](../../apps/cli/tests/ipc_client.rs)); a same-user process can still delete the lock file's contents but not take a held lock |
| B7.8 | T, I | Through `theme-import`, `theme-export` or `profile-export` a client makes the core read or write a file it names | Only same-user clients can connect (B7.1); paths must be absolute and are never executed; import reads through the strict package reader into Glint-owned staging; export writes only a verified archive of an installed release, replacing the named file. The core has no privilege the client lacks | CLI-006, SEC-002 | **Implemented** (CLI-006): absolute paths enforced in `glint-core` and `glint-daemon` (`theme_operations_run_on_the_daemons_installer`, `operations_run_on_the_runtime_and_reach_a_second_client`). Relies on B7.1's same-user restriction. **Gap:** an elevated core would write with elevated rights (the core does not run elevated) |

### B8 Update path

Covers theme updates from every source and registry refreshes. Glint has no
application self-update design; the Windows installer (REL-003) and signed
artifacts (REL-007) are the only planned binary distribution path.

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B8.1 | E | Silent remote code replacement | Manual or opt-in updates by default (`auto_update = false`); metadata refresh is not upgrade | INS-008, CLI-005 | **Implemented**: nothing updates on its own; `glint theme update` needs a yes to the exact release that was shown (`an_update_is_shown_approved_made_and_taken_back` in [`source_update.rs`](../../apps/cli/tests/source_update.rs)) |
| B8.2 | E | Update adds permissions or capabilities | Permission diff shown; explicit approval before activation | INS-008, MGR-006, CAP-004 | **Implemented**: the core compares both packages itself and refuses the update without an approval for each new or newly required permission (`a_new_permission_needs_its_own_approval` in [`source_update.rs`](../../crates/glint-daemon/tests/source_update.rs)); going back leaves off what was taken back meanwhile and asks about what the newer release did not ask for (`going_back_switches_no_permission_on_unseen`); the manager's dialog is MGR-006 |
| B8.3 | T | Update mutates the known-good package in place or breaks rollback | Stage a new version beside the old one; never overwrite the only known-good package; journal and crash rollback | INS-008, INS-005, INS-009 | **Implemented** (INS-003, INS-005, INS-008): releases are stored side by side by digest and never overwritten; an apply journals the prior active profile and every planned native change with its snapshot, and an interruption at any step leaves the previous theme active and is rolled back at the next start, or when the user accepts the offered recovery (`glint recover`) if an adapter is missing (`an_interruption_at_every_step_leaves_the_previous_theme_active` in [`rollback.rs`](../../crates/glint-installer/tests/rollback.rs)); settings that cannot be restored are reported as `GLINT_APPLY_ROLLBACK_INCOMPLETE` (`a_partial_restore_is_reported_as_rollback_incomplete`). An update moves all profiles in one commit, and the replaced release stays for the way back (`a_crash_during_an_update_keeps_the_old_release`, `going_back_restores_the_release_and_what_it_was_allowed`) |
| B8.4 | S | Git branch head moves and is treated as the installed version | Pin commit; checking the head never changes the installed version | SRC-003, PRF-002 | **Implemented**: the commit is recorded, and `glint theme update --check` changes nothing (`a_moving_branch_does_not_move_what_was_named`, `a_theme_from_git_is_pinned_and_its_update_only_looked_at`) |
| B8.5 | S | Same `id`, new origin: an update arrives from a different source | Updates only from the recorded origin; a different origin is a new package that needs explicit disambiguation | INS-004, SCH-004 | **Implemented**: a release of an installed key from another origin is refused whatever its version (`rows_05_and_07_the_same_key_from_another_origin_is_refused` in [`provenance.rs`](../../crates/glint-installer/tests/provenance.rs)); an update from another origin is refused (`only_a_newer_release_from_the_same_source_is_an_update`) |
| B8.6 | T | Downgrade to an older, vulnerable version | Refuse lower versions per lineage without an explicit user action; signing and revocation policy | SEC-005, INS-008 | Partly **Implemented**: an update to the same or a lower version is refused, and going back is a command of its own that reaches only the release the last update replaced (INS-008). Signing and revocation (SEC-005) are Planned |

### B9 Native shell adapters

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B9.1 | D | Theme placement reserves most of the work area, or a crash leaves the reservation behind | Bound placements in the layout engine; idempotent appbar unregister on every exit path; remove stale registrations at start | SRF-003, WIN-003, SRF-005 | Partly **Implemented** on Windows. Missing: a limit on what a theme reserves; one bar may take up to 80 % of a display, and several together more. Giving it back works: the host gives its edges back on hide, close, every request of the system to stop and a stuck shutdown, and a killed core left none behind ([`windows-surfaces.ps1`](../../apps/daemon/e2e/windows-surfaces.ps1) on a hosted runner). Product shell: every runtime shutdown path (requested, control channel closed, failed boot, drop) closes surfaces in reverse order and releases each reservation, reporting any it could not (`present_then_close_releases_every_surface_and_reservation`, `shutdown_runs_every_step_and_reports_each_failure` in [`lifecycle.rs`](../../crates/glint-core/tests/lifecycle.rs); COR-002) |
| B9.2 | S, D | Always-on-top or full-screen overlay imitates OS dialogs (UAC, login, Wi-Fi) or captures the keyboard | Explicit opt-in grants for always-on-top and keyboard capture; full-screen secure-looking prompts blocked; Glint overlays visually distinct; Glint never asks for OS credentials | SEC-003, WIN-005 | Rules **Implemented** in the shell, before any host allocates a surface, and tested on the in-memory host: consent for the exact release for everything above other windows (`overlay`, `popup`) or with the keyboard, no topmost `edge` or `floating` surface without it, at most 80 % of a display, no such surface on a host without Glint's mark, nothing on a locked session ([`overlay_spoofing.rs`](../../crates/glint-shell/tests/overlay_spoofing.rs), [surface rules](../architecture/surfaces.md#what-a-theme-may-do-on-the-desktop-srf-005-sec-003)). The Windows host draws the mark outside the page and reports a locked session; it has been seen on a hosted runner only |
| B9.3 | D | Theme hangs or covers the screen and the user cannot recover | OS-wide recovery hotkey into safe mode; CLI `glint safe-mode` and `glint theme use default`; built-in default theme | WIN-013, CLI-002, THM-001, RND-004, SRF-005 | Partly **Implemented**: Ctrl+Alt+Shift+G closes every surface under Windows and keeps them closed while the theme is changed or safe mode is chosen ([`panic_shortcut.rs`](../../crates/glint-windows/tests/panic_shortcut.rs), [`surface_policy.rs`](../../crates/glint-core/tests/surface_policy.rs)). Ctrl+Alt+Shift+R turns safe mode on, also while a page hangs ([`live_core.rs`](../../crates/glint-windows/tests/live_core.rs)). Planned: both on Linux and macOS |
| B9.4 | T | OS taskbar hidden, system theme or wallpaper changed and not restored | Never hide the taskbar without explicit reversible permission; snapshot and restore per adapter with honest `canRestore` reporting | SRF-005, WIN-002, WIN-010, COR-006 | Partly **Implemented**: a change to the taskbar needs the user's approval and an adapter that can undo it, and no theme can ask for one (`the_taskbar_is_hidden_only_with_approval` in [`surface_policy.rs`](../../crates/glint-core/tests/surface_policy.rs)). No native adapter exists yet |
| B9.5 | E | App launch used to run arbitrary programs, paths, URLs or arguments | Launch only applications enumerated by the adapter, by ID, through documented shell APIs, behind a launch grant | WIN-011 | Planned |
| B9.6 | E | Power or system actions (shutdown, network toggle) triggered by theme code without user intent | Separate action grants; confirmation for destructive actions in the power menu | CAP-004, SRF-001 | Planned |
| B9.7 | E | Theme installs a GNOME extension, KDE global theme or other native component | Never installed implicitly by a `.glint`; separately versioned, opt-in, project-maintained | LNX-008, LNX-009 | Planned |
| B9.8 | E | Autostart or adapters require elevation | Autostart at user login without elevation; no privileged service | COR-008 | **Implemented** ([`login_item.rs`](../../crates/glint-platform/src/login_item.rs)): one entry of the user, never a service or a system-wide file; `app.startup = "manual"` and `glint-daemon --uninstall` remove it. The installer jobs of the [release dry run](../../.github/workflows/release-dry-run.yml) use it; nobody has signed out and in on Windows 11 yet |
| B9.9 | T | Adapter reports success for an action the OS refused | Typed results that distinguish unsupported, permission-denied, unavailable, timeout and failure; confirm the final OS state | CAP-001, SDK-004 | Partly **Implemented**: typed `CapabilityError` codes and categories in `glint-platform` (CAP-001); no native adapter or final-state confirmation yet |

### B10 Build and release supply chain

| ID | STRIDE | Threat | Mitigation | Owner | Status |
|---|---|---|---|---|---|
| B10.1 | E | Untrusted pull requests reach secrets or write tokens | Workflows use `permissions: contents: read`, `persist-credentials: false`, no `pull_request_target` | PRJ-001 | **Implemented**: [`security-analysis.yml`](../../.github/workflows/security-analysis.yml), [`repository-checks.yml`](../../.github/workflows/repository-checks.yml) |
| B10.2 | T | A moved tag in a GitHub Action | Actions pinned to full commit SHAs; Dependabot for Actions | PRJ-001, REL-009 | **Implemented** (pins and [`dependabot.yml`](../../.github/dependabot.yml) for Actions and pip). One exception: the release dry run builds the Arch package in `archlinux:base-devel`, a tag that moves. Arch has one state, today's, and the job updates the container to it first, with `pacman` checking the signatures, so a digest would pin nothing. The job has no secrets and its package is thrown away; before a package from there is given to anyone, that has to change |
| B10.3 | T | Vulnerable or malicious Rust or npm dependency | Exact pins for security-critical crates (`zip = "=9.10.0"` with a reduced feature set, re-run the behaviour tests on upgrade); advisory and license gate | PKG-001, REL-002, REL-009, REL-010 | **Implemented** for known vulnerabilities: the [license and dependency workflow](../../.github/workflows/license-and-dependency-policy.yml) runs `cargo deny` for Rust advisories, licenses, bans and sources, and the [npm advisory gate](../dependency-policy.md#advisories) on every locked npm package. A malicious release without an advisory is caught by review only |
| B10.4 | S | Users cannot tell a real Glint binary from a repackaged one | Signed artifacts and SBOMs; macOS notarization | REL-007, REL-005, MAC-007 | Partly **Implemented**: each build writes a CycloneDX SBOM ([`bill_of_materials.py`](../../scripts/release/bill_of_materials.py)). Signing and notarization wait for the owner's certificates |
| B10.5 | R | Vulnerability reports go to public issues | Private reporting route | PRJ-001 | **Implemented**: [SECURITY.md](../../SECURITY.md) |
| B10.6 | T | Parsers miss malformed input that unit fixtures do not cover | Fuzz the manifest parser and archive reader | [SEC-007](https://github.com/Astraive/Glint/issues/113) | **Implemented** in CI: the [Fuzzing workflow](../../.github/workflows/fuzz.yml) covers the manifest, profile and lock parsers and the archive reader ([procedure](fuzzing.md)). The token, config and IPC parsers are not fuzzed |

## Evidence index

Selected development and spike evidence for the row-level status above.
These checks do not sign off a release.

| Control | Status | Evidence | Verified by |
|---|---|---|---|
| Strict manifest parsing: size, duplicate keys, unknown fields, ID, SemVer, path syntax, capability syntax, renderer kind | Implemented | [`crates/glint-schema/src/parse.rs`](../../crates/glint-schema/src/parse.rs), [`tests/manifest.rs`](../../crates/glint-schema/tests/manifest.rs) | `cargo test -p glint-schema` |
| Bounded two-pass `.glint` validator, typed errors, no writes on rejection, 91 hostile fixtures | Prototyped | [package security spike](../research/spikes/package-security.md) | `cargo test -p glint-spike-package-security` (125 tests on the Windows 11 host) |
| `zip` unsafe helpers documented (measured on 9.8.1, now pinned at 9.10.0) and pinned by tests | Prototyped | [`zip_crate_behaviour.rs`](../../spikes/package-security/tests/zip_crate_behaviour.rs) | same |
| WebView2 lockdown: in-memory origin, CSP header, navigation cancel plus request refusal, new windows blocked, permissions denied, host objects off, origin-checked fixed messages | Prototyped | [Windows appbar spike](../research/spikes/windows-appbar.md) | `cargo run -p spike-windows-appbar --release -- --smoke 9` (10 of 10 checks on one machine; no visual check, SPK-002) |
| Theme asset origin, CSP and navigation policy | Implemented; used by the Windows host | [`crates/glint-renderer`](../../crates/glint-renderer/src/lib.rs), [renderer policy](renderer-policy.md) | `cargo test -p glint-renderer`; `cargo test -p glint-windows --test webview_policy` in a real WebView2; the "Native host spikes" workflow for both WebKits |
| Appbar unregister on every exit path | Prototyped | same | same; Explorer restart and fullscreen not exercised |
| Capability contracts fail closed: typed availability and error codes, undiscovered/unadvertised/stale capabilities never usable, required capabilities block activation before any state change | Implemented (no native adapter reports anything usable yet) | [`crates/glint-platform`](../../crates/glint-platform/src/lib.rs) | `cargo test -p glint-platform` |
| Manager webview lockdown: embedded origin only, no second window, CSP, allow-listed commands without paths, no Tauri core permission | Implemented | [`tauri.conf.json`](../../apps/desktop/src-tauri/tauri.conf.json), [`capabilities/main.json`](../../apps/desktop/src-tauri/capabilities/main.json), [`navigation.rs`](../../apps/desktop/src-tauri/src/navigation.rs) | `cargo test -p glint-desktop`; `node apps/desktop/e2e/window.mjs` in the hosted Windows job (MGR-012); launched on the Windows 11 host against a running and a stopped core (MGR-001) |
| Package reader limits and staging | Development tests; release-gate verification pending | [Package security tests](../../crates/glint-package/tests/security.rs) | `cargo test -p glint-package --test security` |
| Local IPC and CLI routing | Development tests; what is not checked is in B7 | [Daemon IPC tests](../../apps/daemon/tests/ipc.rs), [CLI tests](../../apps/cli/tests/ipc_client.rs), [deadlines](../../crates/glint-ipc/tests/server_deadlines.rs), [access control](../../crates/glint-ipc/tests/access_control.rs) | `cargo test -p glint-daemon-app --test ipc`, `cargo test -p glint-cli --test ipc_client`, `cargo test -p glint-ipc` (add `--ignored` with a second account, see [`repository-checks.yml`](../../.github/workflows/repository-checks.yml)) |
| CI least privilege and pinned actions | Implemented | [`security-analysis.yml`](../../.github/workflows/security-analysis.yml) | `python scripts/check-dependency-policy.py` for the pins; permissions by inspection |
| Fuzzing of the manifest, profile and lock parsers and the archive reader | Runs in CI; a release-gate input | [Fuzzing](fuzzing.md) | [Fuzzing workflow](../../.github/workflows/fuzz.yml); `cargo test -p glint-tests --test fuzz-regressions` |
| npm advisory gate | Implemented | [Dependency policy](../dependency-policy.md#advisories) | `node --test scripts/tests/check-npm-advisories.test.mjs` |
| Private vulnerability reporting | Implemented | [SECURITY.md](../../SECURITY.md) | inspection |

## Non-goals

Glint does not defend against these. Each is a deliberate boundary, consistent
with [SECURITY.md](../../SECURITY.md) and the plan's
[anti-goals](../plan/00-history/decisions-and-open-questions.md#anti-goals--forbidden-assumptions).

1. **A compromised OS, administrator, driver or modified Glint binary.**
2. **Same-user malware (ACT4b).** A process running as the user can already
   read the user's files, edit Glint's SQLite database, config and package
   store, and inject into Glint. Glint's goal is to add no escalation path:
   it never runs elevated and never exposes anything to other users. It does
   not try to protect its own state from the user's own processes.
3. **OS-owned secure surfaces.** Login, lock screen, UAC and Secure Desktop
   are not Glint surfaces; Glint never asks for OS credentials and never
   replaces them.
4. **Pixel-perfect anti-spoofing inside a theme's own surface.** A theme
   decides every pixel of its panel or launcher. Glint limits what that UI
   can *do* (no grants through theme UI, no network by default, no
   full-screen secure prompts), not what it can *draw*.
5. **Theme quality and honesty review.** Official-library review and scanning
   are extra defence for that one registry, never a substitute for the
   runtime sandbox, and say nothing about independent sources.
6. **Creator-side builds.** `glint theme dev` and `build` run the author's
   own Node toolchain and dependencies on the author's machine. Building an
   untrusted repository is the author's risk, as with any `npm install`.
7. **Arbitrary native code from themes.** There is no native extension API in
   v1, so there is nothing to sandbox there. Approved native integrations are
   project-maintained code shipped with Glint.
8. **Anonymity against registries and Git hosts.** Glint minimizes what it
   sends (B6.8) but a host always sees the requesting IP address.

## Residual risks

Risks that remain after every planned mitigation, in priority order. These
are the input to SEC-006's pre-1.0 audit.

| # | Risk | Why it remains | Watch |
|---|---|---|---|
| R1 | Webview engine zero-day escapes the renderer | Engines are large and outside Glint's control; in the MVP an escape reaches the core process directly | Engine version floor, COR-007, RND-008 |
| R2 | Bridge design or implementation bug exposes a method or data beyond a grant | The bridge is new code and the most attractive target | RND-006 hostile suite on every release |
| R3 | Covert exfiltration through channels the CSP does not govern | Engines add features; WebRTC, prefetch and link hand-off differ per engine | RND-006 per engine, B4.5 |
| R4 | Visual phishing inside a granted theme surface | See non-goal 4; a convincing fake Wi-Fi or account prompt can still be drawn | SEC-003, DOC-006 user guidance |
| R5 | Unsigned ecosystem until SEC-005 ships | Provenance can be recorded but not proven; a compromised Git host can push a convincing update | SEC-005, INS-008 permission diff |
| R6 | Colluding packages from the same publisher in one trust group share data | Trust groups trade isolation for memory (about 175 MiB private for two surfaces on WebView2) | RND-005, PERF-001 |
| R7 | WebKitGTK sandbox strength varies by distribution | Linux isolation depends on the distribution's build and settings | RND-008, LNX-006 |
| R8 | OS settings not fully restorable | Some native preferences are not atomic or reversible | `canRestore` reporting, COR-006 |
| R9 | Remote-reference scan at import is heuristic | It cannot see string-built URLs; the CSP is the real control | Keep both layers |
| R10 | Same-user tampering of the package store or grants | Non-goal 2 | Integrity check at boot (COR-005) detects accidents, not attackers |

## Top risks

The ten risks that most deserve engineering attention now, combining impact
and how much of the control is still unbuilt:

1. **Bridge over-exposure** (H01, B4.1, B4.2). Owner RND-003; proven by
   RND-006. The bridge and its hostile suite
   exist; the Windows host uses them.
2. **Single-process MVP plus weak engine isolation** (B4.7, R1, R7). A
   renderer escape or Linux sandbox gap lands in the trusted core. Owners
   RND-008, COR-007.
3. **Exfiltration outside the CSP** (B4.5). Closed and tested on WebView2
   (RND-009); not tried on WebKitGTK and WKWebView. Owner RND-008.
4. **Archive staging races** (B1.2, B1.3, B2.6). The development package
   reader validates a private copy, writes only through open directory
   handles and limits full paths. A process of the same user that edits the
   store afterwards remains out of scope. Owners PKG-001, PKG-007, INS-003.
5. **Git sources bypassing archive rules** (H03, B6.3, B6.4). Owners SRC-004,
   INS-007.
6. **Identity and "official" spoofing without signing** (H05, B3.6, B6.6,
   R5). Owners SCH-004, SEC-005, MGR-005.
7. **Privilege expansion through update, variant, profile or reused `id`**
   (B5.2, B5.3, B8.2, B8.5). Owners CAP-004, INS-008, SCH-005.
8. **Overlay phishing and desktop lockout** (H06, H07, B9.2, B9.3). Owners
   SEC-003, WIN-013, SRF-005.
9. **Resource abuse and prompt floods** (H08, H09, B5.7). Owners SEC-004,
   RND-004.
10. **IPC exposure to other users and squatting** (B7.1, B7.2).
    Implemented by SEC-002; not yet checked on real hardware.

## Backlog gaps

Open controls and coverage gaps. A linked issue identifies an owner, not
completed mitigation; unassigned work is still a proposal.

| Open control or gap | Covers | Tracking |
|---|---|---|
| The same exfiltration fixtures on WebKitGTK and WKWebView; app launch by enumerated ID | B4.5, R3 | RND-008; WIN-011 |
| Per-trust-group webview profile and storage partition | B4.6 | [RND-011](https://github.com/Astraive/Glint/issues/238) |
| Package and registry revocation delivery | B6.7, R5 | [SEC-008](https://github.com/Astraive/Glint/issues/240); signing design in SEC-005, *Proposed* [ADR 0020](../adr/0020-package-and-registry-signing.md) |

## Review triggers

Revisit this document, and bump its revision, when any of these happens:

- A spike or ticket changes a boundary: the renderer backend decision
  (SPK-012, RND-008), the IPC transport (COR-003), the process split (COR-007)
  or the signing model (SEC-005).
- A new capability namespace, SDK method, bridge message, network capability
  or native integration is proposed (CAP-005, any SDK ticket, SCH-005).
- A new package `kind`, manifest field or source type is added.
- A new platform host or packaging mode ships (for example Flatpak or the
  Mac App Store), or a webview engine changes its security model.
- An application self-update mechanism is proposed (none exists today).
- Any H01 to H11 stop condition is hit, or a vulnerability report is
  received.
- Before each milestone gate (QA-M1 to QA-M5) and before the SEC-006 release
  audit.

When a control moves from Planned to Implemented, update its row with the
evidence path and the test that proves it, and add it to the
[evidence index](#evidence-index).
