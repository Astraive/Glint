// Repository-owned fake ports; no host adapter, network, filesystem, or OS state.
import assert from "node:assert/strict";
import test from "node:test";
import {
  type Bridge,
  type BridgeRequest,
  createGlintClient,
  type ThemeRuntimeContext,
  type ThemeSetting,
} from "../src/index.ts";

const context = {
  platform: "linux",
  scale: 1.25,
  bounds: { x: -20, y: 0, width: 640, height: 48 },
  reducedMotion: true,
  locale: "en-IN",
  grants: ["system.audio.read"],
} satisfies ThemeRuntimeContext;

function reply(request: BridgeRequest, value: unknown) {
  return { version: 1, requestId: request.requestId, ok: true, value };
}

test("separately scoped fake ports keep identically named settings independent", async () => {
  const buckets = new Map<string, Map<string, ThemeSetting>>();
  function bindTheme(id: string): Bridge {
    const values = new Map<string, ThemeSetting>();
    buckets.set(id, values);
    return {
      request: async (request) => {
        switch (request.method) {
          case "theme.storage.get":
            assert.deepEqual(Object.keys(request.params), ["key"]);
            return reply(request, values.get(request.params.key) ?? null);
          case "theme.storage.set":
            assert.deepEqual(Object.keys(request.params), ["key", "value"]);
            values.set(request.params.key, request.params.value);
            return reply(request, null);
          default:
            return assert.fail("not a storage operation");
        }
      },
    };
  }

  const first = createGlintClient(bindTheme("fixture.first")).theme.storage;
  const second = createGlintClient(bindTheme("fixture.second")).theme.storage;
  assert.deepEqual(await first.set("show-clock", false), { ok: true, value: undefined });
  assert.deepEqual(await second.get("show-clock"), { ok: true, value: null });
  assert.deepEqual(await second.set("show-clock", true), { ok: true, value: undefined });
  assert.deepEqual(await first.get("show-clock"), { ok: true, value: false });
  assert.deepEqual(await second.get("show-clock"), { ok: true, value: true });
  assert.equal(buckets.size, 2);
});

test("runtime context reflects the host reading and does not forward unrelated fields", async () => {
  const sdk = createGlintClient({
    request: async (request) => {
      assert.equal(request.method, "theme.context.get");
      assert.deepEqual(request.params, {});
      return reply(request, { ...context, internalDiagnostic: "not part of the context" });
    },
  });
  const observed = await sdk.theme.context.get();
  assert.deepEqual(observed, { ok: true, value: context });
  if (!observed.ok) assert.fail("the host supplied valid context");
  assert.ok(Object.isFrozen(observed.value));
  assert.ok(Object.isFrozen(observed.value.bounds));
});

test("invalid, denied, and unavailable settings do not produce fake success", async () => {
  let requests = 0;
  const sdk = createGlintClient({
    request: async (request) => {
      requests++;
      if (request.method === "theme.storage.set") {
        return {
          version: 1,
          requestId: request.requestId,
          ok: false,
          error: { kind: "permission-denied", message: "Fixture rejected the write." },
        };
      }
      if (request.method === "theme.context.get") {
        return reply(request, { ...context, reducedMotion: undefined });
      }
      return reply(request, "x".repeat(1025));
    },
  });
  assert.equal((await sdk.theme.storage.get("not a key")).ok, false);
  assert.equal((await sdk.theme.storage.set("setting", Infinity)).ok, false);
  assert.equal(requests, 0);
  assert.deepEqual(await sdk.theme.storage.set("setting", true), {
    ok: false,
    error: { kind: "permission-denied", message: "Fixture rejected the write." },
  });
  assert.equal((await sdk.theme.storage.get("setting")).ok, false);
  assert.equal((await sdk.theme.context.get()).ok, false);

  const offline = createGlintClient({
    request: () => Promise.reject(new Error("fixture unavailable")),
  });
  const result = await offline.theme.context.get();
  if (result.ok) assert.fail("an unavailable host cannot supply a context");
  assert.equal(result.error.kind, "unavailable");
});
