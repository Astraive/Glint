// QA-002: every method of the client in three states, and what happens when a
// state changes under a running control. The host is the SDK's in-memory mock.
import assert from "node:assert/strict";
import test from "node:test";
import type { CapabilityAvailability, CapabilityId, EventReading } from "@glint/types";
import { createControlStore } from "../src/control-store.ts";
import {
  type BridgeError,
  createGlintClient,
  type GlintClient,
  type Result,
  WRITE_CAPABILITIES,
} from "../src/index.ts";
import { createMockHost, type MockHost } from "../src/mock.ts";

const audio = { topic: "audio", percent: 40, muted: false } as const;
const brightness = { topic: "brightness", percent: 50 } as const;
const workspaces = { topic: "workspaces", active: 2, count: 3 } as const;
const readings: EventReading[] = [
  audio,
  workspaces,
  { topic: "battery", percent: 80, charging: true },
  { topic: "clock", unixSeconds: 1_700_000_000 },
  { topic: "network", online: true },
  brightness,
];
const all = {
  "system.audio.read": "supported",
  "system.audio.write": "supported",
  "system.battery.read": "supported",
  "system.network.read": "supported",
  "desktop.workspaces.read": "supported",
  "desktop.workspaces.switch": "supported",
  "system.brightness.write": "supported",
  "system.power.sleep": "supported",
  "system.power.shutdown": "supported",
} as const satisfies Partial<Record<CapabilityId, CapabilityAvailability["state"]>>;

const host = () => createMockHost({ capabilities: all, readings, surfaces: ["launcher"] });
const ok = (value: unknown) => ({ ok: true, value });
const ignore = () => {};

interface Row {
  readonly call: (client: GlintClient) => Promise<Result<unknown>>;
  /** The bridge method, for hosts that refuse it. */
  readonly method: Parameters<MockHost["fail"]>[0];
  readonly expected?: unknown;
  /** The capability that decides; without one the host itself refuses. */
  readonly needs?: CapabilityId;
}

const matrix: Record<string, Row> = {
  "capabilities.get": {
    call: (glint) => glint.capabilities.get("system.audio.read"),
    method: "capabilities.get",
    expected: { state: "supported" },
  },
  "capabilities.subscribe": {
    call: (glint) => glint.capabilities.subscribe(["system.audio.read"], ignore),
    method: "capabilities.subscribe",
  },
  "events.snapshot": {
    call: (glint) => glint.events.snapshot(["audio"]),
    method: "events.snapshot",
    expected: { sequence: 1, values: [audio] },
    needs: "system.audio.read",
  },
  "events.subscribe": {
    call: (glint) => glint.events.subscribe(["workspaces"], ignore),
    method: "events.subscribe",
    needs: "desktop.workspaces.read",
  },
  "surfaces.toggle": {
    call: (glint) => glint.surfaces.toggle("launcher"),
    method: "surfaces.toggle",
    expected: undefined,
  },
  "surfaces.show": {
    call: (glint) => glint.surfaces.show("launcher"),
    method: "surfaces.show",
    expected: undefined,
  },
  "surfaces.close": {
    call: (glint) => glint.surfaces.close("launcher"),
    method: "surfaces.close",
    expected: undefined,
  },
  "system.audio.set": {
    call: (glint) => glint.system.audio.set({ percent: 55 }),
    method: "system.audio.set",
    expected: { ...audio, percent: 55 },
    needs: "system.audio.write",
  },
  "system.brightness.set": {
    call: (glint) => glint.system.brightness.set(70),
    method: "system.brightness.set",
    expected: { ...brightness, percent: 70 },
    needs: "system.brightness.write",
  },
  "system.power.sleep": {
    call: (glint) => glint.system.power.sleep(),
    method: "system.power.sleep",
    expected: undefined,
    needs: "system.power.sleep",
  },
  "system.power.shutDown": {
    call: (glint) => glint.system.power.shutDown({ restart: true }),
    method: "system.power.shutdown",
    expected: undefined,
    needs: "system.power.shutdown",
  },
  "desktop.workspaces.switchTo": {
    call: (glint) => glint.desktop.workspaces.switchTo(3),
    method: "desktop.workspaces.switch",
    expected: { ...workspaces, active: 3 },
    needs: "desktop.workspaces.switch",
  },
  "theme.storage.get": {
    call: (glint) => glint.theme.storage.get("clock"),
    method: "theme.storage.get",
    expected: null,
  },
  "theme.storage.set": {
    call: (glint) => glint.theme.storage.set("clock", "24h"),
    method: "theme.storage.set",
    expected: undefined,
  },
  "theme.context.get": {
    call: (glint) => glint.theme.context.get(),
    method: "theme.context.get",
  },
  "theme.tokens.get": {
    call: (glint) => glint.theme.tokens.get(),
    method: "theme.tokens.get",
    expected: { scheme: "dark", values: {} },
  },
  "theme.channels.publish": {
    call: (glint) => glint.theme.channels.publish("page", "power"),
    method: "theme.channel.publish",
    expected: undefined,
  },
  "theme.channels.subscribe": {
    call: (glint) => glint.theme.channels.subscribe("page", ignore),
    method: "theme.channel.subscribe",
  },
};

function methodsOf(value: object, prefix = ""): string[] {
  return Object.entries(value).flatMap(([name, member]) =>
    typeof member === "function" ? [prefix + name] : methodsOf(member, `${prefix}${name}.`),
  );
}

function errorOf(result: Result<unknown>): BridgeError["kind"] {
  if (result.ok) assert.fail("a refused call reported success");
  return result.error.kind;
}

test("the matrix has a row for every method of the client", () => {
  assert.deepEqual(
    methodsOf(createGlintClient(host().bridge)).sort(),
    Object.keys(matrix).sort(),
  );
});

for (const [name, row] of Object.entries(matrix)) {
  test(`${name}: supported, denied and unavailable`, async () => {
    const supported = await row.call(createGlintClient(host().bridge));
    assert.equal(supported.ok, true);
    if ("expected" in row) assert.deepEqual(supported, ok(row.expected));

    const denied = host();
    if (row.needs) denied.setCapability(row.needs, "permission-required");
    else denied.fail(row.method, { kind: "permission-denied", message: "Refused." });
    assert.equal(errorOf(await row.call(createGlintClient(denied.bridge))), "permission-denied");

    const unavailable = host();
    if (row.needs) unavailable.setCapability(row.needs, "unavailable");
    else unavailable.connect(false);
    assert.equal(errorOf(await row.call(createGlintClient(unavailable.bridge))), "unavailable");

    // A refused write changed nothing.
    for (const refused of [denied, unavailable]) {
      refused.connect(true);
      const values = await createGlintClient(refused.bridge).events.snapshot(["clock"]);
      assert.deepEqual(values, ok({ sequence: 1, values: [readings[3]] }));
      assert.equal(refused.shown.size, 0);
    }
  });
}

test("an answer that does not confirm the change is not a success", async () => {
  for (const value of [null, true, { topic: "audio" }, { ...audio, percent: 101 }]) {
    const glint = createGlintClient({
      request: async ({ requestId }) => ({ version: 1, requestId, ok: true, value }),
    });
    assert.equal(errorOf(await glint.system.audio.set({ muted: true })), "failure");
    assert.equal(errorOf(await glint.desktop.workspaces.switchTo(1)), "failure");
    assert.equal(errorOf(await glint.system.brightness.set(50)), "failure");
  }
  // Nor is a request that no host could carry out ever sent.
  const mock = host();
  const glint = createGlintClient(mock.bridge);
  for (const change of [{}, { percent: 101 }, { percent: 1.5 }, { percent: Number.NaN }]) {
    assert.equal(errorOf(await glint.system.audio.set(change)), "unsupported");
  }
  assert.equal(errorOf(await glint.desktop.workspaces.switchTo(0)), "unsupported");
  assert.equal(errorOf(await glint.system.brightness.set(101)), "unsupported");
  assert.equal(mock.requests.length, 0);
});

const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

function control(mock: MockHost) {
  const store = createControlStore(createGlintClient(mock.bridge), {
    topic: "audio",
    read: "system.audio.read",
    write: {
      capability: WRITE_CAPABILITIES["system.audio.set"],
      send: (client, change: { percent?: number; muted?: boolean }) =>
        client.system.audio.set(change),
    },
  });
  const stop = store.subscribe(ignore);
  return { store, stop };
}

test("losing the network, the audio device or a workspace is seen at once", async () => {
  const mock = host();
  const seen: unknown[] = [];
  const glint = createGlintClient(mock.bridge);
  await glint.events.subscribe(["audio", "network", "workspaces"], (event) => {
    if (!event.ok) seen.push(event.error.kind);
    else if (event.value.type === "update") seen.push(event.value.event);
    else seen.push(event.value.snapshot.values.map((value) => value.topic));
  });
  mock.setReading({ topic: "network", online: false });
  mock.removeReading("audio");
  mock.setReading({ topic: "workspaces", active: 1, count: 2 });
  assert.deepEqual(seen, [
    ["audio", "network", "workspaces"],
    { topic: "network", online: false },
    ["network", "workspaces"],
    { topic: "workspaces", active: 1, count: 2 },
  ]);
  // The device is gone: a change of it fails, and so does the workspace.
  assert.equal(errorOf(await glint.system.audio.set({ muted: true })), "unavailable");
  assert.equal(errorOf(await glint.desktop.workspaces.switchTo(3)), "unavailable");
});

test("a control follows its device and its capabilities", async () => {
  const mock = host();
  const { store, stop } = control(mock);
  assert.equal(store.getSnapshot().state, "loading");
  await settle();
  const ready = { state: "ready", value: audio, pending: null, writeError: null };
  assert.deepEqual(store.getSnapshot(), ready);

  mock.removeReading("audio");
  assert.equal(store.getSnapshot().state, "unavailable");
  mock.setReading(audio);
  assert.deepEqual(store.getSnapshot(), ready);

  // Only the change is taken away; the value stays, and nothing is sent.
  mock.setCapability("system.audio.write", "permission-required");
  assert.deepEqual(store.getSnapshot(), { ...ready, state: "read-only" });
  const before = mock.requests.length;
  assert.equal(errorOf(await store.write({ percent: 1 })), "permission-denied");
  assert.equal(mock.requests.length, before);

  // Losing the reading clears the value in the same turn.
  mock.setCapability("system.audio.read", "permission-required");
  const denied = store.getSnapshot();
  assert.equal(denied.state, "permission-denied");
  assert.ok(!("value" in denied));

  // Allowed again: it comes back by itself.
  mock.setCapability("system.audio.read", "supported");
  mock.setCapability("system.audio.write", "supported");
  await settle();
  assert.deepEqual(store.getSnapshot(), ready);

  mock.connect(false);
  assert.equal(store.getSnapshot().state, "unavailable");
  assert.equal(errorOf(await store.write({ percent: 1 })), "unavailable");
  mock.connect(true);
  store.reconnect();
  await settle();
  assert.deepEqual(store.getSnapshot(), ready);
  stop();
  assert.equal(store.getSnapshot().state, "loading");
});

test("a host that cannot report capabilities leaves every control read-only", async () => {
  const mock = host();
  mock.fail("capabilities.subscribe", { kind: "unsupported", message: "Older host." });
  const { store, stop } = control(mock);
  await settle();
  assert.equal(store.getSnapshot().state, "read-only");
  assert.equal((await store.write({ muted: true })).ok, false);
  stop();
});
