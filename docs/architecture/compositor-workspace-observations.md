# Sway and Niri workspace observations (LNX-011)

The Linux host crate has separate read-only workspace providers for Sway and
Niri. Callers supply a session discovery result and one complete IPC record
from that session. These providers do not read the process environment, find
or connect to sockets, send requests, subscribe, or change the desktop. No
application, SDK bridge, grant, or advertised capability is changed.

## What each provider reads

| Compositor | Protocol evidence | Workspace snapshot and events |
|---|---|---|
| Sway | A complete native-endian `i3-ipc` GET_VERSION reply that reports `variant: "sway"`; the frame header is shared with i3. | GET_WORKSPACES reports nodes with seat0 focus and per-output visibility as separate flags. Workspace events report the change and nullable current/old workspace references. Their embedded tree nodes do not carry GET_WORKSPACES focus semantics, so a caller must supply a fresh snapshot when it needs current workspace state. |
| Niri | A newline-delimited JSON `Ok.Version` reply with nonblank version text; the text can be customized by the build. | `Ok.Workspaces` and `WorkspacesChanged` contain full lists. The provider also reads `WorkspaceActivated` and `WorkspaceUrgencyChanged`. Identify workspaces by ID, not their position on an output. Activation on one output does not imply global focus. |

Session hints cannot prove either protocol. A known incompatible session
returns `unsupported-session`; missing evidence returns
`temporary-unavailable`; an invalid expected record or a protocol request
failure returns `adapter-failure`. A supplied observation error is preserved,
including `permission-denied` and `timeout`. A valid empty snapshot stays
distinct from any failure. Unrelated event types do not produce a workspace
event. The decoders do not authenticate the sender or synchronize records
across connections.

## Fixtures and verification

- `cargo test -p glint-linux --test sway --locked` reads framed fixture
  snapshots and workspace events. It exercises variant detection, separate
  visibility and focus, nullable reload references, and typed failures.
- `cargo test -p glint-linux --test niri --locked` reads line-delimited fixture
  snapshots and workspace events. It distinguishes local indices from IDs,
  per-output activation from focus, full-list replacement from an activation
  event, and an unavailable observation from a real empty reply.

[Fixture provenance and protocol references](../../crates/glint-linux/tests/fixtures/README.md)
identify the source revisions; those versions are references, not support
claims or observed hardware pins.

| Native configuration | Hands-on verification |
|---|---|
| Linux, Sway Wayland | Pending / not run: no native Sway environment was exercised. |
| Linux, Niri Wayland | Pending / not run: no native Niri environment was exercised. |

The [OS test matrix](../quality/test-matrix.md) and [ADR 0002](../adr/0002-windows-11-only-hands-on-test-host.md)
distinguish portable tests from native verification. Neither row is part of
[LNX-006](https://github.com/Astraive/Glint/issues/209), which covers Arch with
Hyprland and the KDE Plasma and GNOME Wayland fallbacks.
