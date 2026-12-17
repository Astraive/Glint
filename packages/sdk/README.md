# Glint theme SDK

`@glint/sdk` is the private workspace client for a host-provided theme bridge.
It does not discover hosts, create native windows, grant permissions, or speak
the core daemon's local IPC protocol directly. The API and the bridge protocol
are unreleased; current tests run against synthetic ports.

```ts
import { createGlintClient, type Bridge } from "@glint/sdk";

async function inspect(bridge: Bridge) {
  const glint = createGlintClient(bridge);
  const availability = await glint.capabilities.get("surface.control-center");
  if (!availability.ok) return availability.error.kind;
  // A capability result is a hint, not authorization for another request.
  if (availability.value.state !== "supported") return availability.value.state;
  const toggled = await glint.surfaces.toggle("control-center");
  return toggled.ok ? "toggled" : toggled.error.kind;
}
```

## React binding

`@glint/sdk/react` is an optional React 19 subpath. Supply an existing
`GlintClient` as `<GlintProvider client={client}>` and use `useGlint()` inside
that tree. Nested providers can supply another client. Missing a provider
is a render error rather than a fallback transport. Providing or reading
the context does not contact the host or confer permission; client
operations still return the host's typed result. The base `@glint/sdk`
entry does not import React.

`useClock`, `useAudio`, `useBattery` and `useWorkspaces` each observe one
of the existing typed event topics. They return a tagged reading and a
manual `reconnect()` callback. Server rendering and a new subscription
start at `loading` without a fabricated value. Audio and workspace values
are read-only; none of the hooks exposes a setter. A missing reading,
denial, or disconnected port clears the value. Reconnect retires the old
port and waits for a new snapshot, and cleanup releases current or late
ports. These values are observations, not capability grants.

An immediate capability-revocation hook still requires a typed host
invalidation signal. The current bridge has point-in-time capability
queries, not a capability event topic, and does not expose audio or
workspace write operations.

## Host-port contract

- Requests carry `version: 1`, a unique `requestId`, a typed `method`, and
  `params`. Replies echo both identity fields and provide either
  `{ ok: true, value }` or `{ ok: false, error: { kind, message } }`. Request
  IDs correlate replies; they do not authenticate a host or grant access.
- `capabilities.get` returns a typed availability record. `surfaces.toggle`
  expects a wire `null` acknowledgement; the public success value is
  `undefined`. A lookup can faithfully report read-only or unavailable
  status without confirming any action. An action reports success only when
  the host acknowledges it, not on permission failure, timeout, or transport
  failure. Actions are never retried automatically. A timeout does not mean
  an already-sent action was cancelled; the host confirms actual state.
- `events.snapshot(topics)` reads a fresh snapshot. `events.subscribe` opens a
  host port whose first matching reply contains a snapshot. An update frame
  carries the same version/request ID, `type: "update"`, a sequence number, and
  one normalized reading. A resync frame has `type: "snapshot"` and
  `snapshot`; `type: "closed"` retires the stream with an unavailable result.
- Call the returned subscription's `reconnect()` when its host connection can
  be re-established. It releases the old port and awaits a replacement
  snapshot before publishing new updates. Sequence gaps within a lease are
  allowed (the core filters and coalesces events); stale deliveries from a
  retired lease are ignored. Unobserve with `unsubscribe()`, which remains
  safe to call twice. Host ports must release their provider interests when
  closed. Before the snapshot, startup messages are bounded; missing or
  invalid provider readings are not fabricated.
- Snapshot and update sequences must be nonnegative safe JS integers.
  The SDK rejects out-of-range values instead of losing precision. Event
  fields are derived from the [portable Rust event model](../../crates/glint-events/src/model.rs),
  and capability states match the [Rust capability contract](../../crates/glint-platform/src/capabilities.rs).
  Wire adapters are responsible for scoping subscriptions and actions to
  granted permissions and for not leaking native identifiers or sensitive data.

## Theme settings and context

With a host-bound package bridge, `theme.storage.get(key)` reads a bounded
scalar setting. `theme.storage.set(key, value)` succeeds only on a host
acknowledgement; an absent key is `null`. Keys are 1–64 ASCII characters,
start with a letter and may contain letters, digits, underscores and
hyphens. Settings are booleans, finite numbers or strings up to 1024 UTF-16
code units. No package ID, namespace, path, or origin is supplied by a
theme. A production host must independently bind the verified identity,
enforce consent and quotas, and refuse unsupported operations. Fake-port
isolation does not establish deployed renderer or storage isolation.

`theme.context.get()` validates and projects the host's platform, positive
scale, logical bounds, reduced-motion value and locale into a read-only
snapshot. A missing or malformed response yields a typed error, never a
simulated context. No grants, tokens, native values, or cross-surface core
channels are introduced by this facet. See [proposed ADR 0016](../../docs/adr/0016-scoped-theme-settings-and-context.md).

## Verification

Run `pnpm --filter @glint/sdk test` and
`pnpm --filter @glint/sdk exec tsc --noEmit`. The Rust event and availability
typegen tests check for drift in their corresponding checked-in shared types.
Native WebView wiring and Windows, Linux, and macOS desktop tests are outside
this client.
