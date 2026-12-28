# SDK reference

> Pre-release. `@glint/sdk` is a private workspace package, version 0.0.0. It is
> not published to npm, and everything here can change without notice until the
> first tagged Glint release. The hosts for Windows and macOS and the
> optional one for Linux show them; elsewhere the in-memory mock stands in.

Every call returns a `Result`: `{ ok: true, value }` or
`{ ok: false, error: { kind, message } }`. Nothing throws because a host refused,
and nothing is retried. The five kinds of error:

| Kind | Meaning | What to do |
|---|---|---|
| `unsupported` | This host or system cannot do it, or the input is not valid | Hide the control, or fix the call |
| `permission-denied` | The user did not allow it, or took it back | Say so; never ask for it again and again |
| `unavailable` | It cannot be done now: no device, no service, no host | Show it as missing; it may come back |
| `timeout` | No answer in 5 s (`timeoutMs`) | The action may still happen; read the value |
| `failure` | Anything else | Show the last confirmed value |

A **capability** is what the system must offer; a **permission** is what the user
allows one exact release of a theme. The host checks both for each call. The
states of the hooks are the same five for every reading: `loading`, `ready`,
`read-only`, `permission-denied` and `unavailable`.

`pnpm --filter @glint/sdk run docs:check` fails when an exported method has no
section here, a section lacks one of its parts, or a capability differs from what
the SDK uses.

## Connect

### `connectGlint(options?)`

- **Input:** `timeoutMs`, 1 to 120000 ms, default 5000
- **Output:** a `GlintClient` for the host that shows the page
- **Capability:** none
- **Permission:** none; connecting grants nothing
- **Systems:** the same on all systems
- **Errors:** throws `RangeError` for an invalid timeout; a missing host shows as `unavailable` in each call
- **Rate:** call it once per page
- **Privacy:** sends nothing
- **Fallback:** in an ordinary browser every call answers `unavailable`, so the page still renders

```ts
import { connectGlint } from "@glint/sdk";

const glint = connectGlint();
```

### `createGlintClient(bridge, options?)`

- **Input:** a `Bridge`, and the options of `connectGlint`
- **Output:** a `GlintClient` over that bridge
- **Capability:** none
- **Permission:** none; the bridge decides
- **Systems:** the same on all systems
- **Errors:** throws `RangeError` for an invalid timeout
- **Rate:** call it once per bridge
- **Privacy:** sends nothing
- **Fallback:** themes use `connectGlint`; this one is for tests and hosts

```ts
import { createGlintClient } from "@glint/sdk";
import { createMockHost } from "@glint/sdk/mock";

const glint = createGlintClient(createMockHost().bridge);
```

### `createHostBridge(port)`

- **Input:** a `HostPort`: `post(text)` and `onmessage`, both JSON text
- **Output:** a `Bridge`
- **Capability:** none
- **Permission:** none; a request never names a theme, the host knows whose page it is
- **Systems:** WebView2, WebKitGTK and WKWebView differ below the port only
- **Errors:** messages that are not valid JSON or belong to no request are ignored
- **Rate:** one per page; it takes over `onmessage`
- **Privacy:** the port carries what the theme asks for and nothing else
- **Fallback:** `connectGlint` calls it when the host put a port on the page

```ts
import { createGlintClient, createHostBridge, type HostPort } from "@glint/sdk";

declare const port: HostPort;
const glint = createGlintClient(createHostBridge(port));
```

## Capabilities

### `capabilities.get(id)`

- **Input:** a `CapabilityId`
- **Output:** `CapabilityAvailability`: `supported`, `read-only`, `permission-required`, `experimental`, or `unavailable` with a reason
- **Capability:** none; it can ask about any
- **Permission:** none; the answer already counts what the user allowed
- **Systems:** the reason names what is missing on this system; see the [registry](../../docs/spec/capabilities-v1.md)
- **Errors:** `unsupported` for an unknown ID, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** answers once; ask again only after something changed; use `subscribe` to follow it
- **Privacy:** tells what the computer can do, not what is on it
- **Fallback:** treat an error like `unavailable`

```ts
const wifi = await glint.capabilities.get("system.network.read");
if (wifi.ok && wifi.value.state === "unavailable") console.log(wifi.value.reason.detail);
```

### `capabilities.subscribe(ids, listener)`

- **Input:** distinct `CapabilityId`s, and a listener
- **Output:** a `BridgeSubscription`; the listener gets all of them at once, first the current state and then on every change
- **Capability:** none; it can ask about any
- **Permission:** none; taking a permission back is such a change
- **Systems:** the core asks the system again every 15 s, so a change is seen within that time
- **Errors:** `unsupported` for unknown or repeated IDs and for hosts without subscriptions, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** at most one message per change
- **Privacy:** as for `capabilities.get`
- **Fallback:** without it every control of the hooks is `read-only`

```ts
const followed = await glint.capabilities.subscribe(["system.audio.write"], (readings) => {
  if (readings.ok) console.log(readings.value[0]?.availability.state);
});
if (followed.ok) followed.value.unsubscribe();
```

## Events

### `events.snapshot(topics)`

- **Input:** distinct topics: `audio`, `battery`, `brightness`, `clock`, `network`, `workspaces`
- **Output:** `EventSnapshot`: a sequence number and one reading per topic that has one
- **Capability:** `system.audio.read` for `audio`, `system.battery.read` for `battery`, `system.brightness.read` for `brightness`, `system.network.read` for `network`, `desktop.workspaces.read` for `workspaces`; none for `clock`
- **Permission:** the same capabilities, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. `workspaces` needs a session with workspaces
- **Errors:** `permission-denied` or `unavailable` when one topic is not allowed or not there, `unsupported` for an unknown topic, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** answers once; ask again only after something changed
- **Privacy:** volume, charge, brightness, online state and the number of workspaces; no names of devices, networks or windows
- **Fallback:** leave a topic out and ask again when one of them is refused

```ts
const now = await glint.events.snapshot(["clock", "battery"]);
if (now.ok) console.log(now.value.values);
```

### `events.subscribe(topics, listener)`

- **Input:** distinct topics, and a listener
- **Output:** an `EventSubscription`; the listener gets a snapshot first, then updates, and a new snapshot when readings were lost
- **Capability:** `system.audio.read` for `audio`, `system.battery.read` for `battery`, `system.brightness.read` for `brightness`, `system.network.read` for `network`, `desktop.workspaces.read` for `workspaces`; none for `clock`
- **Permission:** the same capabilities, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. `workspaces` needs a session with workspaces
- **Errors:** as for `events.snapshot`; the listener gets one last error when the host closes it
- **Rate:** clock once a second at most; volume changes are merged; the rest on change
- **Privacy:** as for `events.snapshot`; released with `unsubscribe()`, which the hooks do for you
- **Fallback:** call `reconnect()` when the host is back

```ts
const watch = await glint.events.subscribe(["network"], (event) => {
  if (!event.ok) console.log(event.error.kind);
  else if (event.value.type === "update") console.log(event.value.event);
});
if (watch.ok) watch.value.unsubscribe();
```

## Surfaces

### `surfaces.toggle(id)`

- **Input:** the ID of a surface this theme declares
- **Output:** nothing; the host shows the surface, or hides it when it is shown
- **Capability:** `surface.<id>` of that surface
- **Permission:** what the surface itself needs: `overlay` and `popup` placement or `exclusive` focus need the user's consent
- **Systems:** a system that cannot place the surface refuses it
- **Errors:** `permission-denied` for a surface the theme does not declare, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** one call per user action
- **Privacy:** nothing leaves the theme
- **Fallback:** hide the button when the surface is refused

```ts
await glint.surfaces.toggle("control-center");
```

### `surfaces.show(id)`

- **Input:** the ID of a surface this theme declares
- **Output:** nothing; the host shows the surface, and one that is shown stays
- **Capability:** `surface.<id>` of that surface
- **Permission:** what the surface itself needs: `overlay` and `popup` placement or `exclusive` focus need the user's consent
- **Systems:** a system that cannot place the surface refuses it
- **Errors:** `permission-denied` for a surface the theme does not declare, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** when there is something new to see; a message or a level that shows itself for a moment uses it, and `surfaces.close` afterwards
- **Privacy:** nothing leaves the theme
- **Fallback:** a surface that is not shown must not be the only place that says something

```ts
await glint.surfaces.show("notification");
```

### `surfaces.close(id)`

- **Input:** the ID of a surface this theme declares
- **Output:** nothing; the host hides the surface; hiding a hidden one is fine
- **Capability:** `surface.<id>` of that surface
- **Permission:** what the surface itself needs: `overlay` and `popup` placement or `exclusive` focus need the user's consent
- **Systems:** a system that cannot place the surface refuses it
- **Errors:** `permission-denied` for a surface the theme does not declare, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** one call per user action
- **Privacy:** nothing leaves the theme
- **Fallback:** hide the button when the surface is refused

```ts
addEventListener("keydown", (event) => {
  if (event.key === "Escape") void glint.surfaces.close("control-center");
});
```

## System

### `system.audio.set(change)`

- **Input:** `percent`, a whole number from 0 to 100, or `muted`, or both
- **Output:** the `audio` reading that the system reports after the change, which can differ from the request
- **Capability:** `system.audio.write`
- **Permission:** `system.audio.write`, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. Planned: Windows with WIN-006
- **Errors:** `permission-denied`, `unavailable` without an output device, `unsupported` for invalid input, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** each call is one write; use `useAudio().setVolume` for a slider, it merges them to one per 50 ms
- **Privacy:** changes the default output device for everyone who hears it
- **Fallback:** show the value `read-only`

```ts
const louder = await glint.system.audio.set({ percent: 60 });
if (louder.ok) console.log(louder.value.percent); // what the system reports
```

### `system.brightness.set(percent)`

- **Input:** a whole number from 0 to 100
- **Output:** the `brightness` reading that the system reports after the change, which can differ from the request
- **Capability:** `system.brightness.write`
- **Permission:** `system.brightness.write`, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. An external display often cannot be changed
- **Errors:** `permission-denied`, `unavailable` without such a display, `unsupported` for invalid input or a host that cannot do it, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** each call is one write; use `useBrightness().setBrightness` for a slider, it merges them to one per 50 ms
- **Privacy:** changes the display for everyone who looks at it
- **Fallback:** show the value `read-only`

```ts
const dimmer = await glint.system.brightness.set(40);
if (dimmer.ok) console.log(dimmer.value.percent); // what the system reports
```

### `system.power.sleep()`

- **Input:** none
- **Output:** nothing; an answer means that the system accepted it, not that it has happened
- **Capability:** `system.power.sleep`
- **Permission:** `system.power.sleep`, granted to the theme; its sensitivity is high
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock, which only writes it down
- **Errors:** `permission-denied`, `unavailable`, `unsupported` when the host cannot do it, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** one call per user action, after the user confirmed it in the theme
- **Privacy:** ends or pauses the work of everyone who uses the computer
- **Fallback:** hide the button

```ts
const slept = await glint.system.power.sleep();
if (!slept.ok) console.log(slept.error.kind);
```

### `system.power.shutDown(options?)`

- **Input:** `restart`, default `false`: start again afterwards
- **Output:** nothing; an answer means that the system accepted it, not that it has happened
- **Capability:** `system.power.shutdown`
- **Permission:** `system.power.shutdown`, granted to the theme; its sensitivity is high
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock, which only writes it down
- **Errors:** `permission-denied`, `unavailable`, `unsupported` when the host cannot do it, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** one call per user action, after the user confirmed it in the theme
- **Privacy:** ends or pauses the work of everyone who uses the computer
- **Fallback:** hide the button

```ts
await glint.system.power.shutDown({ restart: true });
```

### `desktop.workspaces.switchTo(index)`

- **Input:** a workspace, counted from 1
- **Output:** the `workspaces` reading after the change
- **Capability:** `desktop.workspaces.switch`
- **Permission:** `desktop.workspaces.switch`, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. Windows has no public API for virtual desktops, so it stays `unavailable` there
- **Errors:** `permission-denied`, `unavailable` for a workspace that is gone, `unsupported` for a number below 1, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** one call per user action
- **Privacy:** names and contents of workspaces are never given out
- **Fallback:** show the workspaces without buttons

```ts
const moved = await glint.desktop.workspaces.switchTo(2);
if (moved.ok) console.log(moved.value.active);
```

## Theme

### `theme.storage.get(key)`

- **Input:** a key: 1 to 64 letters, digits, `_` or `-`, starting with a letter
- **Output:** a boolean, number or string, or `null` when nothing is stored
- **Capability:** none
- **Permission:** none; it only concerns the theme itself
- **Systems:** the same on all systems
- **Errors:** `unsupported` for an invalid key, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** answers once; ask again only after something changed
- **Privacy:** stored by Glint for this package only; another theme cannot read it, and an update of the theme can
- **Fallback:** use the default of the setting

```ts
const format = await glint.theme.storage.get("clock-format");
const use24 = format.ok && format.value === "24h";
```

### `theme.storage.set(key, value)`

- **Input:** a key: 1 to 64 letters, digits, `_` or `-`, starting with a letter; a boolean, a finite number or a string of up to 1024 UTF-16 units
- **Output:** nothing; an answer means that it is stored
- **Capability:** none
- **Permission:** none; it only concerns the theme itself
- **Systems:** the same on all systems
- **Errors:** `unsupported` for an invalid key or value, `failure` when the theme already has 128 keys, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** one write per change; do not store on every frame
- **Privacy:** do not store anything personal; it is plain data in Glint's database
- **Fallback:** keep the value for this session

```ts
await glint.theme.storage.set("clock-format", "24h");
```

### `theme.context.get()`

- **Input:** none
- **Output:** `platform`, `scale`, `bounds` of the surface in logical pixels, `reducedMotion`, `locale` and `grants`, the capabilities the user allowed and that are usable
- **Capability:** none
- **Permission:** none; it only concerns the theme itself
- **Systems:** `platform` is `windows`, `linux`, `macos` or `other`
- **Errors:** `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** answers once; ask again only after something changed; CSS `prefers-reduced-motion` follows the system by itself
- **Privacy:** the language and the size of one surface; no names, no list of monitors
- **Fallback:** use CSS media queries and the browser's defaults

```ts
const context = await glint.theme.context.get();
if (context.ok && context.value.reducedMotion) document.body.classList.add("still");
```

### `theme.tokens.get()`

- **Input:** none
- **Output:** `scheme` and the `values` of the active [design tokens](../../docs/architecture/design-tokens.md) by name, with the defaults filled in
- **Capability:** none
- **Permission:** none; it only concerns the theme itself
- **Systems:** the same on all systems
- **Errors:** `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** answers once; ask again only after something changed
- **Privacy:** only the theme's own colours and sizes
- **Fallback:** keep the same values as custom properties in the CSS

```ts
const tokens = await glint.theme.tokens.get();
if (tokens.ok) document.body.dataset.scheme = tokens.value.scheme;
```

### `theme.channels.publish(channel, value)`

- **Input:** a channel: 1 to 64 letters, digits, `_` or `-`, starting with a letter; a boolean, a finite number or a string of up to 1024 UTF-16 units
- **Output:** nothing; an answer means that the core passed it on
- **Capability:** none
- **Permission:** none; it only concerns the theme itself
- **Systems:** the same on all systems
- **Errors:** `unsupported` for an invalid name or value, `failure` when the theme already uses 32 channels, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** up to one per frame; every message goes through the core
- **Privacy:** only the surfaces of the same release hear it; the last value is kept until Glint stops
- **Fallback:** each surface works without the others

```ts
await glint.theme.channels.publish("page", "power");
```

### `theme.channels.subscribe(channel, listener)`

- **Input:** a channel, and a listener
- **Output:** a `BridgeSubscription`; the listener gets the last value, or `null`, and then every new one, its own included
- **Capability:** none
- **Permission:** none; it only concerns the theme itself
- **Systems:** the same on all systems
- **Errors:** `unsupported` for an invalid name, `timeout`, `failure` (malformed answer), `unavailable` (no host)
- **Rate:** as often as the surfaces publish
- **Privacy:** as for `theme.channels.publish`
- **Fallback:** each surface works without the others

```ts
const page = await glint.theme.channels.subscribe("page", (value) => {
  if (value.ok) console.log(value.value);
});
if (page.ok) page.value.unsubscribe();
```

## React

The hooks need React 19 and live in `@glint/sdk/react`. They render `loading` on
the server and until the host has answered, and release their subscriptions when
the last component that uses them goes away. `reconnect()` asks the host again.

### `GlintProvider`

- **Input:** `client`, and children
- **Output:** the children, with the client for every hook below
- **Capability:** none
- **Permission:** none; it opens nothing
- **Systems:** the same on all systems
- **Errors:** none
- **Rate:** one per page
- **Privacy:** sends nothing
- **Fallback:** a nested provider gives its children another client

```tsx
import { connectGlint } from "@glint/sdk";
import { GlintProvider } from "@glint/sdk/react";
import { createRoot } from "react-dom/client";

const root = createRoot(document.body);
root.render(<GlintProvider client={connectGlint()}>…</GlintProvider>);
```

### `useGlint()`

- **Input:** none
- **Output:** the `GlintClient` of the nearest provider; its calls return typed results
- **Capability:** none
- **Permission:** none by itself
- **Systems:** the same on all systems
- **Errors:** throws when there is no `GlintProvider`
- **Rate:** no request
- **Privacy:** sends nothing
- **Fallback:** put the provider around the whole page

```tsx
const glint = useGlint();
return <button onClick={() => glint.surfaces.toggle("launcher")}>Search</button>;
```

### `useCapabilities(...ids)`

- **Input:** the `CapabilityId`s this component needs
- **Output:** `state` of the question, and `stateOf(id)`: `ready`, `read-only`, `permission-denied`, `unavailable` or `loading`
- **Capability:** none; it can ask about any
- **Permission:** none; the answer already counts what the user allowed
- **Systems:** as for `capabilities.subscribe`
- **Errors:** `stateOf` answers `unavailable` for a capability that was not named
- **Rate:** renders on change
- **Privacy:** as for `capabilities.get`
- **Fallback:** an older host answers `unavailable`

```tsx
const { stateOf } = useCapabilities("system.network.toggle");
return <button disabled={stateOf("system.network.toggle") !== "ready"}>Wi-Fi</button>;
```

### `useClock()`

- **Input:** none
- **Output:** `value.unixSeconds`, the time of the host
- **Capability:** none
- **Permission:** none
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. The time zone and language are the browser's
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** renders once a second at most
- **Privacy:** nothing personal
- **Fallback:** leave the clock out; do not show the browser's time as the host's

```tsx
const clock = useClock();
if (clock.state !== "ready") return null;
return <time>{new Date(clock.value.unixSeconds * 1000).toLocaleTimeString()}</time>;
```

### `useBattery()`

- **Input:** none
- **Output:** `value.percent` and `value.charging`
- **Capability:** `system.battery.read`
- **Permission:** `system.battery.read`, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. A computer without a battery stays `unavailable`
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** renders on change
- **Privacy:** charge level only
- **Fallback:** leave it out

```tsx
const battery = useBattery();
return battery.state === "ready" ? <span>{battery.value.percent} %</span> : null;
```

### `useBrightness()`

- **Input:** none
- **Output:** `value` that the host confirmed, `pending`, `writeError`, and `setBrightness(percent)`
- **Capability:** `system.brightness.read`; `system.brightness.write` to change it
- **Permission:** `system.brightness.read`; `system.brightness.write` to change it, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. An external display often reports none
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** renders on change; writes are merged as for `useAudio`
- **Privacy:** one number; no name of the display
- **Fallback:** `read-only` keeps the value and refuses changes; leave it out when there is none

```tsx
const brightness = useBrightness();
return "value" in brightness ? <span>{brightness.value.percent} %</span> : null;
```

### `useNetwork()`

- **Input:** none
- **Output:** `value.online`
- **Capability:** `system.network.read`
- **Permission:** `system.network.read`, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. 
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** renders on change
- **Privacy:** no network name, address or location
- **Fallback:** leave it out

```tsx
const network = useNetwork();
return network.state === "ready" && !network.value.online ? <b>Offline</b> : null;
```

### `useAudio()`

- **Input:** none
- **Output:** `value` that the host confirmed, `pending` for what was asked for and is not confirmed, `writeError`, and `setVolume` and `setMuted`, which resolve with the confirmed value
- **Capability:** `system.audio.read`; `system.audio.write` to change it
- **Permission:** `system.audio.read`; `system.audio.write` to change it, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. Planned: Windows with WIN-006
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** renders on change; writes are merged to one per 50 ms and the last one always goes out
- **Privacy:** as for `system.audio.set`
- **Fallback:** `read-only` keeps the value and refuses changes without asking the host; never show `pending` as done

```tsx
const audio = useAudio();
if (!("value" in audio)) return null;
return (
  <input
    type="range"
    aria-label="Volume"
    disabled={audio.state !== "ready"}
    value={audio.pending?.percent ?? audio.value.percent}
    onChange={(event) => audio.setVolume(Number(event.target.value))}
  />
);
```

### `useWorkspaces()`

- **Input:** none
- **Output:** `value.active` and `value.count`, `pending`, `writeError`, and `switchTo(index)`
- **Capability:** `desktop.workspaces.read`; `desktop.workspaces.switch` to change it
- **Permission:** `desktop.workspaces.read`; `desktop.workspaces.switch` to change it, granted to the theme
- **Systems:** no system has a provider yet, so it is `unavailable` everywhere except in the mock. Windows has no public API for virtual desktops, so it stays `unavailable` there
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** renders on change
- **Privacy:** no names or contents of workspaces
- **Fallback:** `read-only` shows them without buttons

```tsx
const spaces = useWorkspaces();
if (!("value" in spaces)) return null;
const all = Array.from({ length: spaces.value.count }, (_, n) => n + 1);
return all.map((n) => (
  <button key={n} disabled={spaces.state !== "ready"} onClick={() => spaces.switchTo(n)}>
    {n}
  </button>
));
```

### `useThemeContext()`

- **Input:** none
- **Output:** `value`, the answer of `theme.context.get`
- **Capability:** none
- **Permission:** none
- **Systems:** as for `theme.context.get`
- **Errors:** `state` is `permission-denied` or `unavailable` with `error`, and the value is gone
- **Rate:** asks once; `reconnect()` asks again
- **Privacy:** as for `theme.context.get`
- **Fallback:** use the browser's defaults

```tsx
const context = useThemeContext();
const locale = context.state === "ready" ? context.value.locale : undefined;
return <time>{new Date().toLocaleDateString(locale)}</time>;
```

## Mock

For tests, and to look at a theme without Glint.

### `createMockHost(options?)`

- **Input:** `capabilities`, `readings`, `context`, `tokens` and the `surfaces` the theme declares; what is not named is unavailable
- **Output:** a `bridge`, and `setReading`, `removeReading`, `setCapability`, `fail` and `connect` to change the host while the theme runs
- **Capability:** checks them like a real host
- **Permission:** none; it is not a host
- **Systems:** the same on all systems
- **Errors:** those of a real host
- **Rate:** answers at once
- **Privacy:** everything stays in memory
- **Fallback:** never ship it in a theme

```ts
import { createGlintClient } from "@glint/sdk";
import { createMockHost } from "@glint/sdk/mock";

const host = createMockHost({
  capabilities: { "system.audio.read": "supported" },
  readings: [{ topic: "audio", percent: 40, muted: false }],
});
const glint = createGlintClient(host.bridge);
host.setCapability("system.audio.read", "permission-required");
```
