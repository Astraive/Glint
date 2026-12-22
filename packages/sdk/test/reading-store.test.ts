import assert from "node:assert/strict";
import test from "node:test";
import {
  createGlintClient,
  type Bridge,
  type BridgeSubscriptionPort,
  type BridgeSubscriptionRequest,
} from "../src/index.ts";
import { createReadingStore } from "../src/reading-store.ts";

const flush = () => new Promise<void>((resolve) => setImmediate(resolve));
const audio = { topic: "audio", percent: 32, muted: false } as const;

function port(
  req: BridgeSubscriptionRequest,
  value: unknown,
  close: () => void,
): BridgeSubscriptionPort {
  return {
    response: { version: 1, requestId: req.requestId, ok: true, value },
    close,
  };
}

test("readings come from the current port; reconnect clears data and ignores the old port", async () => {
  const observed: {
    request: BridgeSubscriptionRequest;
    deliver: (raw: unknown) => void;
    closed: number;
  }[] = [];
  let mutations = 0;
  const bridge: Bridge = {
    request: async () => {
      mutations++;
      throw new Error("read stores never issue requests");
    },
    subscribe: async (request, deliver) => {
      assert.deepEqual(request.params.topics, ["audio"]);
      const entry = { request, deliver, closed: 0 };
      const initial = observed.push(entry) === 1 ? [audio] : [];
      return port(request, { sequence: 1, values: initial }, () => entry.closed++);
    },
  };
  const store = createReadingStore(createGlintClient(bridge), "audio", "read-only");
  assert.deepEqual(store.getSnapshot(), { state: "loading" });
  const removeFirst = store.subscribe(() => {});
  const removeSecond = store.subscribe(() => {});
  await flush();
  const old = observed[0];
  if (!old) assert.fail("first host subscription missing");
  assert.equal(observed.length, 1);
  assert.deepEqual(store.getSnapshot(), { state: "read-only", value: audio });

  removeFirst();
  assert.equal(old.closed, 0);
  store.reconnect();
  assert.deepEqual(store.getSnapshot(), { state: "loading" });
  old.deliver({
    version: 1,
    requestId: old.request.requestId,
    type: "update",
    sequence: 2,
    event: { ...audio, percent: 99 },
  });
  await flush();
  assert.equal(old.closed, 1);
  const current = observed[1];
  if (!current) assert.fail("replacement host subscription missing");
  assert.equal(store.getSnapshot().state, "unavailable");
  assert.equal("value" in store.getSnapshot(), false);
  current.deliver({
    version: 1,
    requestId: current.request.requestId,
    type: "update",
    sequence: 2,
    event: { ...audio, percent: 71 },
  });
  assert.deepEqual(store.getSnapshot(), {
    state: "read-only",
    value: { ...audio, percent: 71 },
  });
  current.deliver({ version: 1, requestId: current.request.requestId, type: "closed" });
  assert.equal(store.getSnapshot().state, "unavailable");
  assert.equal("value" in store.getSnapshot(), false);
  removeSecond();
  assert.equal(current.closed, 1);
  assert.deepEqual(store.getSnapshot(), { state: "loading" });
  assert.equal(mutations, 0);
});

test("typed permission denial never supplies a fake reading", async () => {
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: async (request) => ({
      response: {
        version: 1,
        requestId: request.requestId,
        ok: false,
        error: { kind: "permission-denied", message: "Synthetic permission denied." },
      },
      close: () => {},
    }),
  });
  const store = createReadingStore(sdk, "battery", "ready");
  const remove = store.subscribe(() => {});
  await flush();
  assert.deepEqual(store.getSnapshot(), {
    state: "permission-denied",
    error: { kind: "permission-denied", message: "Synthetic permission denied." },
  });
  remove();
});

test("unsubscribe retires a port whose handshake arrives after the component leaves", async () => {
  let deliverHandshake: (() => void) | undefined;
  let closed = 0;
  let renders = 0;
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: (request) =>
      new Promise<BridgeSubscriptionPort>((resolve) => {
        deliverHandshake = () =>
          resolve(
            port(
              request,
              { sequence: 1, values: [{ topic: "clock", unixSeconds: 30 }] },
              () => closed++,
            ),
          );
      }),
  });
  const store = createReadingStore(sdk, "clock", "ready");
  const remove = store.subscribe(() => renders++);
  await flush();
  if (!deliverHandshake) assert.fail("host port was not opened");
  remove();
  const observed = renders;
  deliverHandshake();
  await flush();
  assert.equal(closed, 1);
  assert.equal(renders, observed);
  assert.deepEqual(store.getSnapshot(), { state: "loading" });
});
