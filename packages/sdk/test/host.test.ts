// The JSON transport to a host, against a fake port. Two themes stay apart
// because each page has its own port and no message names a theme.
import assert from "node:assert/strict";
import test from "node:test";
import { type Bridge, connectGlint, createGlintClient, createHostBridge } from "../src/index.ts";
import type { HostPort } from "../src/host.ts";
import { createMockHost } from "../src/mock.ts";

/** Serializes everything between a page and `bridge`, like a webview does. */
function wire(bridge: Bridge) {
  const sent: string[] = [];
  const closers = new Map<string, () => void>();
  const port: HostPort = {
    onmessage: null,
    post(text) {
      sent.push(text);
      const request = JSON.parse(text);
      const deliver = (message: unknown) => port.onmessage?.(JSON.stringify(message));
      if (request.method === "subscription.close") {
        closers.get(request.requestId)?.();
      } else if (request.method.endsWith(".subscribe")) {
        void bridge.subscribe?.(request, deliver).then((opened) => {
          closers.set(request.requestId, opened.close);
          deliver(opened.response);
        });
      } else {
        void bridge.request(request).then(deliver);
      }
    },
  };
  return { port, sent };
}

test("requests, subscriptions and their release travel as JSON text", async () => {
  const mock = createMockHost({
    capabilities: { "system.audio.read": "supported", "system.audio.write": "supported" },
    readings: [{ topic: "audio", percent: 10, muted: false }],
  });
  const { port, sent } = wire(mock.bridge);
  const glint = createGlintClient(createHostBridge(port));
  const seen: number[] = [];
  const opened = await glint.events.subscribe(["audio"], (event) => {
    if (!event.ok) return;
    const reading =
      event.value.type === "update" ? event.value.event : event.value.snapshot.values[0];
    if (reading?.topic === "audio") seen.push(reading.percent);
  });
  assert.ok(opened.ok);
  assert.equal((await glint.system.audio.set({ percent: 30 })).ok, true);
  opened.value.unsubscribe();
  opened.value.unsubscribe();
  mock.setReading({ topic: "audio", percent: 99, muted: false });
  assert.deepEqual(seen, [10, 30]);
  assert.deepEqual(
    sent.map((text) => JSON.parse(text).method),
    ["events.subscribe", "system.audio.set", "subscription.close"],
  );
  // Noise on the port reaches nobody.
  for (const noise of ["", "{", "null", "[]", '{"requestId":1}', '{"requestId":"sdk-0"}']) {
    port.onmessage?.(noise);
  }
});

test("two themes with the same key and channel do not see each other", async () => {
  const [first, second] = [createMockHost(), createMockHost()].map((mock) =>
    createGlintClient(createHostBridge(wire(mock.bridge).port)),
  );
  assert.ok(first && second);
  const heard: unknown[] = [];
  await second.theme.channels.subscribe("page", (value) => heard.push(value));
  await first.theme.storage.set("clock", "24h");
  await first.theme.channels.publish("page", "power");
  assert.deepEqual(await second.theme.storage.get("clock"), { ok: true, value: null });
  assert.deepEqual(heard, [{ ok: true, value: null }]);
});

test("the surfaces of one theme share a channel", async () => {
  const mock = createMockHost();
  const [panel, center] = [0, 1].map(() =>
    createGlintClient(createHostBridge(wire(mock.bridge).port)),
  );
  assert.ok(panel && center);
  const heard: unknown[] = [];
  const opened = await center.theme.channels.subscribe("page", (value) =>
    heard.push(value.ok && value.value),
  );
  await panel.theme.channels.publish("page", "audio");
  await panel.theme.channels.publish("page", "power");
  // Whoever comes later starts with the last value.
  await panel.theme.channels.subscribe("page", (value) => heard.push(value.ok && value.value));
  assert.ok(opened.ok);
  opened.value.unsubscribe();
  await panel.theme.channels.publish("page", false);
  assert.deepEqual(heard, [null, "audio", "power", "power", false]);
  assert.equal((await panel.theme.channels.publish("not a name", 1)).ok, false);
});

test("outside a host every call says so", async () => {
  const glint = connectGlint();
  const [context, events] = await Promise.all([
    glint.theme.context.get(),
    glint.events.subscribe(["clock"], () => assert.fail("no host, no events")),
  ]);
  assert.ok(!context.ok && context.error.kind === "unavailable");
  assert.ok(!events.ok && events.error.kind === "unavailable");
});
