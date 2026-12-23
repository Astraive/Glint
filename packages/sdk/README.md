# Glint theme SDK

`@glint/sdk` is how a theme talks to Glint: what the time, the volume or the
workspaces are, what it may change, its own settings, and its surfaces. It is a
private workspace package and pre-release; nothing is published to npm.

Every method, with its capability, errors and an example, is in the
[reference](API.md).

```tsx
import { connectGlint } from "@glint/sdk";
import { GlintProvider, useClock } from "@glint/sdk/react";
import { createRoot } from "react-dom/client";

function Clock() {
  const clock = useClock();
  if (clock.state !== "ready") return null;
  return <time>{new Date(clock.value.unixSeconds * 1000).toLocaleTimeString()}</time>;
}

createRoot(document.body).render(
  <GlintProvider client={connectGlint()}>
    <Clock />
  </GlintProvider>,
);
```

| Entry | What it has |
|---|---|
| `@glint/sdk` | The client. No dependencies, no React |
| `@glint/sdk/react` | The provider and the hooks, for React 19 |
| `@glint/sdk/mock` | A host in memory, for tests and previews |

Rules the SDK keeps:

- A value is always one the host reported. There are no defaults that look like
  readings, and a change is `pending` until the host confirms it.
- A control follows the capability it needs. When the user takes a permission
  back, the hook says so in the same render and sends nothing more.
- Nothing is retried. A timeout does not mean that an action did not happen.
- The page never says which theme it is. The host knows, and answers for it.

Which CSS and JavaScript a theme can use is the
[browser baseline](../../docs/spec/browser-baseline.md).

## Bridge protocol, version 1

A host puts `window.glintHost` on the page before any theme code runs: `post`
takes JSON text, and the host calls `onmessage` with JSON text.

- A request has `version`, a unique `requestId`, `method` and `params`. The
  answer repeats the first two and has `ok: true` with `value`, or `ok: false`
  with `error: { kind, message }`. Request IDs match answers; they prove nothing.
- `events.subscribe`, `capabilities.subscribe` and `theme.channel.subscribe` stay
  open. The answer is the current state. Later messages repeat `version` and
  `requestId` and have a `type`: `update` or `snapshot` for events,
  `capabilities`, `value` for a channel, or `closed`, with the error that ended
  it. `subscription.close` releases one.
- Event sequence numbers grow and may skip. A `snapshot` replaces everything
  before it. Messages of a released subscription are ignored.
- The host checks capabilities and permissions for every request. The Rust side
  is [`glint-renderer`'s bridge](../../crates/glint-renderer/src/bridge.rs); both sides are tested
  on the same [fixtures](../../tests/bridge-fixtures/README.md).

Names and shapes are proposed in
[ADR 0016](../../docs/adr/0016-scoped-theme-settings-and-context.md).

## Verification

`pnpm --filter @glint/sdk test`, `typecheck` and `docs:check`. The tests use the
mock and fake ports; no test talks to a real system.
