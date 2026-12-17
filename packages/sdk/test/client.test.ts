// Repository-owned synthetic bridge messages. No native host or package code.
import assert from "node:assert/strict";
import test from "node:test";
import { createGlintClient, type BridgeRequest } from "../src/index.ts";

function success(request: BridgeRequest, value: unknown) {
  return { version: 1, requestId: request.requestId, ok: true, value };
}

test("sends distinct IDs and receives typed capability and toggle results", async () => {
  const requests: BridgeRequest[] = [];
  const sdk = createGlintClient({
    request: async (request) => {
      requests.push(request);
      return success(
        request,
        request.method === "capabilities.get" ? { state: "read-only" } : null,
      );
    },
  });
  const [capability, action] = await Promise.all([
    sdk.capabilities.get("system.audio.read"),
    sdk.surfaces.toggle("control-center"),
  ]);
  assert.deepEqual(capability, { ok: true, value: { state: "read-only" } });
  assert.deepEqual(action, { ok: true, value: undefined });
  assert.deepEqual(
    requests.map(({ method, params }) => [method, params]),
    [
      ["capabilities.get", { id: "system.audio.read" }],
      ["surfaces.toggle", { id: "control-center" }],
    ],
  );
  assert.equal(new Set(requests.map(({ requestId }) => requestId)).size, 2);
});

test("host errors stay distinct and a refused action is never retried", async () => {
  for (const kind of [
    "unsupported",
    "permission-denied",
    "unavailable",
    "timeout",
    "failure",
  ] as const) {
    let attempts = 0;
    const sdk = createGlintClient({
      request: async (request) => {
        attempts += 1;
        return {
          version: 1,
          requestId: request.requestId,
          ok: false,
          error: { kind, message: "synthetic" },
        };
      },
    });
    assert.deepEqual(await sdk.surfaces.toggle("panel"), {
      ok: false,
      error: { kind, message: "synthetic" },
    });
    assert.equal(attempts, 1);
  }
});

test("mismatched request IDs, versions, and payloads fail rather than report success", async () => {
  const sdk = createGlintClient({
    request: async (request) => ({ ...success(request, null), requestId: "other" }),
  });
  const version = createGlintClient({
    request: async (request) => ({ ...success(request, null), version: 99 }),
  });
  const malformed = createGlintClient({
    request: async (request) => success(request, { state: "unavailable" }),
  });
  for (const result of [
    await sdk.surfaces.toggle("panel"),
    await version.surfaces.toggle("panel"),
    await malformed.capabilities.get("surface.panel"),
  ]) {
    if (result.ok) assert.fail("invalid replies must fail");
    assert.equal(result.error.kind, "failure");
  }
});

test("a stalled bridge times out and a rejected bridge is unavailable", async () => {
  const stalled = createGlintClient({ request: () => new Promise(() => {}) }, { timeoutMs: 1 });
  const disconnected = createGlintClient({
    request: async () => {
      throw new Error("internal transport");
    },
  });
  const timedOut = await stalled.surfaces.toggle("panel");
  const unavailable = await disconnected.surfaces.toggle("panel");
  if (timedOut.ok || unavailable.ok) assert.fail("bridge failures must not report success");
  assert.equal(timedOut.error.kind, "timeout");
  assert.equal(unavailable.error.kind, "unavailable");
  assert.doesNotMatch(unavailable.error.message, /internal transport/);
});

test("custom surface IDs match the canonical segment grammar", async () => {
  const requests: BridgeRequest[] = [];
  const sdk = createGlintClient({
    request: async (request) => {
      requests.push(request);
      return success(request, null);
    },
  });
  assert.equal((await sdk.surfaces.toggle("custom:2foo.example-clock")).ok, true);
  for (const id of ["custom:foo--bar.valid", "custom:foo-.valid"] as const) {
    const result = await sdk.surfaces.toggle(id);
    if (result.ok) assert.fail("invalid custom IDs must be rejected");
    assert.equal(result.error.kind, "unsupported");
  }
  assert.equal(requests.length, 1);
});

test("unavailable reasons are the canonical Rust wire tags", async () => {
  const known = createGlintClient({
    request: async (request) =>
      success(request, {
        state: "unavailable",
        reason: { kind: "not-advertised", detail: "synthetic absent device" },
      }),
  });
  const invalid = createGlintClient({
    request: async (request) =>
      success(request, {
        state: "unavailable",
        reason: { kind: "fake-reason", detail: "never a Rust tag" },
      }),
  });
  assert.deepEqual(await known.capabilities.get("surface.panel"), {
    ok: true,
    value: {
      state: "unavailable",
      reason: { kind: "not-advertised", detail: "synthetic absent device" },
    },
  });
  const result = await invalid.capabilities.get("surface.panel");
  if (result.ok) assert.fail("an unrecognized reason tag must not be accepted");
  assert.equal(result.error.kind, "failure");
});
