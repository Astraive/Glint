// The client against the exchanges that the Rust bridge is tested on.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  createGlintClient,
  type GlintClient,
  type Result,
  TOPIC_CAPABILITIES,
  WRITE_CAPABILITIES,
} from "../src/index.ts";

const fixture = (name: string) =>
  JSON.parse(
    readFileSync(new URL(`../../../tests/bridge-fixtures/${name}.json`, import.meta.url), "utf8"),
  );

type Call = (client: GlintClient, params: never) => Promise<Result<unknown>>;
const ignore = () => {};
const calls: Record<string, Call> = {
  "capabilities.get": (glint, { id }) => glint.capabilities.get(id),
  "capabilities.subscribe": (glint, { ids }) => glint.capabilities.subscribe(ids, ignore),
  "events.snapshot": (glint, { topics }) => glint.events.snapshot(topics),
  "events.subscribe": (glint, { topics }) => glint.events.subscribe(topics, ignore),
  "surfaces.toggle": (glint, { id }) => glint.surfaces.toggle(id),
  "surfaces.show": (glint, { id }) => glint.surfaces.show(id),
  "surfaces.close": (glint, { id }) => glint.surfaces.close(id),
  "system.audio.set": (glint, change) => glint.system.audio.set(change),
  "desktop.workspaces.switch": (glint, { index }) => glint.desktop.workspaces.switchTo(index),
  "system.brightness.set": (glint, { percent }) => glint.system.brightness.set(percent),
  "system.power.sleep": (glint) => glint.system.power.sleep(),
  "system.power.shutdown": (glint, options) => glint.system.power.shutDown(options),
  "theme.storage.get": (glint, { key }) => glint.theme.storage.get(key),
  "theme.storage.set": (glint, { key, value }) => glint.theme.storage.set(key, value),
  "theme.context.get": (glint) => glint.theme.context.get(),
  "theme.channel.publish": (glint, { channel, value }) =>
    glint.theme.channels.publish(channel, value),
  "theme.channel.subscribe": (glint, { channel }) =>
    glint.theme.channels.subscribe(channel, ignore),
};

for (const { name, request, value, error } of fixture("exchanges").exchanges) {
  test(`exchange: ${name}`, async () => {
    const sent: unknown[] = [];
    const answer = (raw: { version: number; requestId: string }) => {
      const { version, requestId, ...operation } = raw;
      assert.equal(version, 1);
      sent.push(operation);
      return error
        ? { version, requestId, ok: false, error: { kind: error, message: "Refused." } }
        : { version, requestId, ok: true, value };
    };
    const client = createGlintClient({
      request: async (raw) => answer(raw),
      subscribe: async (raw) => ({ response: answer(raw), close: ignore }),
    });
    const call = calls[request.method];
    assert.ok(call, request.method);
    const result = await call(client, request.params as never);
    assert.deepEqual(sent, [request]);
    if (error) assert.ok(!result.ok && result.error.kind === error);
    else assert.ok(result.ok, JSON.stringify(result));
  });
}

test("both sides ask for the same capabilities", () => {
  assert.deepEqual(fixture("requirements"), {
    topics: TOPIC_CAPABILITIES,
    writes: WRITE_CAPABILITIES,
  });
});
