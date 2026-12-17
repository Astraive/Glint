// Repository-owned synthetic event readings. No host adapter or native state.
import assert from "node:assert/strict";
import test from "node:test";
import {
  createGlintClient,
  type Bridge,
  type BridgeSubscriptionRequest,
  type EventDelivery,
  type Result,
} from "../src/index.ts";

const volume = (percent: number) => ({ topic: "audio" as const, percent, muted: false });
const snapshot = (sequence: number, percent: number) => ({ sequence, values: [volume(percent)] });
const ready = (request: { requestId: string }, value: unknown) => ({
  version: 1,
  requestId: request.requestId,
  ok: true,
  value,
});
const update = (request: { requestId: string }, sequence: number, percent: number) => ({
  version: 1,
  requestId: request.requestId,
  type: "update",
  sequence,
  event: volume(percent),
});

test("snapshot reads validate canonical values rather than invent provider data", async () => {
  const sdk = createGlintClient({
    request: async (request) => {
      assert.equal(request.method, "events.snapshot");
      assert.deepEqual(request.params, { topics: ["audio"] });
      return ready(request, snapshot(17, 29));
    },
  });
  assert.deepEqual(await sdk.events.snapshot(["audio"]), { ok: true, value: snapshot(17, 29) });
  const malformed = createGlintClient({
    request: async (request) => ready(request, snapshot(18, 101)),
  });
  const result = await malformed.events.snapshot(["audio"]);
  if (result.ok) assert.fail("out-of-range volume cannot become a snapshot");
  assert.equal(result.error.kind, "failure");
});

test("reconnect replaces the lease and emits its fresh snapshot before early updates", async () => {
  const observed: Result<EventDelivery>[] = [];
  const streams: {
    request: BridgeSubscriptionRequest;
    emit: (raw: unknown) => void;
    closed: number;
  }[] = [];
  const bridge: Bridge = {
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: async (request, emit) => {
      const stream = { request, emit, closed: 0 };
      const n = streams.push(stream);
      if (n === 2) emit(update(request, 4, 71));
      return {
        response: ready(request, n === 1 ? snapshot(80, 31) : snapshot(3, 70)),
        close: () => {
          stream.closed += 1;
        },
      };
    },
  };
  const result = await createGlintClient(bridge).events.subscribe(["audio"], (event) =>
    observed.push(event),
  );
  if (!result.ok) assert.fail(result.error.message);
  const first = streams[0];
  if (!first) assert.fail("initial stream was not opened");
  first.emit(update(first.request, 83, 40)); // filtered/coalesced gaps are normal
  first.emit(update(first.request, 83, 99)); // duplicate sequence is stale
  assert.deepEqual(await result.value.reconnect(), { ok: true, value: undefined });
  first.emit(update(first.request, 999, 99)); // retired lease must be inert
  const second = streams[1];
  if (!second) assert.fail("replacement stream was not opened");
  assert.notEqual(first.request.requestId, second.request.requestId);
  assert.deepEqual(observed, [
    { ok: true, value: { type: "snapshot", snapshot: snapshot(80, 31) } },
    { ok: true, value: { type: "update", sequence: 83, event: volume(40) } },
    { ok: true, value: { type: "snapshot", snapshot: snapshot(3, 70) } },
    { ok: true, value: { type: "update", sequence: 4, event: volume(71) } },
  ]);
  result.value.unsubscribe();
  result.value.unsubscribe();
  second.emit(update(second.request, 5, 72));
  assert.equal(observed.length, 4);
  assert.deepEqual(
    streams.map((stream) => stream.closed),
    [1, 1],
  );
  assert.equal((await result.value.reconnect()).ok, false);
});

test("a timed-out subscription closes the port when its late handshake arrives", async () => {
  let finish: (() => void) | undefined;
  let closed = 0;
  let calls = 0;
  const sdk = createGlintClient(
    {
      request: async () => {
        throw new Error("not expected");
      },
      subscribe: (request) =>
        new Promise((resolve) => {
          finish = () =>
            resolve({
              response: ready(request, snapshot(1, 20)),
              close: () => {
                closed += 1;
              },
            });
        }),
    },
    { timeoutMs: 1 },
  );
  const result = await sdk.events.subscribe(["audio"], () => {
    calls += 1;
  });
  if (result.ok) assert.fail("a late handshake is a timeout");
  assert.equal(result.error.kind, "timeout");
  assert.ok(finish);
  finish();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(closed, 1);
  assert.equal(calls, 0);
});

test("bad event data retires the lease and cannot reach the subscriber as a success", async () => {
  let sendBad: (() => void) | undefined;
  let closed = 0;
  const observed: Result<EventDelivery>[] = [];
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: async (request, emit) => {
      sendBad = () => emit(update(request, 2, 123));
      return {
        response: ready(request, snapshot(1, 10)),
        close: () => {
          closed += 1;
        },
      };
    },
  });
  const result = await sdk.events.subscribe(["audio"], (event) => observed.push(event));
  if (!result.ok) assert.fail(result.error.message);
  assert.ok(sendBad);
  sendBad();
  sendBad();
  assert.equal(observed.length, 2);
  const invalid = observed[1];
  if (!invalid || invalid.ok) assert.fail("malformed delivery must report a typed failure");
  assert.equal(invalid.error.kind, "failure");
  result.value.unsubscribe();
  assert.equal(closed, 1);
});

test("an update emitted by the snapshot listener cannot overtake queued updates", async () => {
  let emitLater: (() => void) | undefined;
  const sequences: number[] = [];
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: async (request, deliver) => {
      deliver(update(request, 2, 11));
      emitLater = () => deliver(update(request, 3, 12));
      return { response: ready(request, snapshot(1, 10)), close: () => {} };
    },
  });
  const result = await sdk.events.subscribe(["audio"], (message) => {
    if (message.ok && message.value.type === "snapshot") emitLater?.();
    if (message.ok && message.value.type === "update") sequences.push(message.value.sequence);
  });
  if (!result.ok) assert.fail(result.error.message);
  assert.deepEqual(sequences, [2, 3]);
  result.value.unsubscribe();
});

test("a sparse topic list is refused before the bridge can acquire a provider", async () => {
  let sent = 0;
  const sdk = createGlintClient({
    request: async (request) => {
      sent += 1;
      return ready(request, { sequence: 1, values: [] });
    },
  });
  const topics = new Array<"audio">(1);
  const result = await sdk.events.snapshot(topics);
  if (result.ok) assert.fail("missing topic must not reach the bridge");
  assert.equal(result.error.kind, "unsupported");
  assert.equal(sent, 0);
});

test("a close hook can unsubscribe reentrantly without allowing a replacement port", async () => {
  let onClose: (() => void) | undefined;
  let opened = 0;
  let closed = 0;
  const observed: Result<EventDelivery>[] = [];
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: async (request) => {
      opened += 1;
      return {
        response: ready(request, snapshot(opened, 10)),
        close: () => {
          closed += 1;
          onClose?.();
        },
      };
    },
  });
  const initial = await sdk.events.subscribe(["audio"], (message) => observed.push(message));
  if (!initial.ok) assert.fail(initial.error.message);
  onClose = initial.value.unsubscribe;
  const replacement = await initial.value.reconnect();
  if (replacement.ok) assert.fail("unsubscribe must win over the in-progress reconnect");
  assert.equal(replacement.error.kind, "unavailable");
  assert.equal(opened, 1);
  assert.equal(closed, 1);
  assert.equal(observed.length, 1);
});

test("a nested reconnect in a close hook supersedes the older operation", async () => {
  let onFirstClose: (() => void) | undefined;
  let nested: Promise<Result<void>> | undefined;
  let opened = 0;
  const closed: number[] = [];
  const observed: Result<EventDelivery>[] = [];
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: async (request) => {
      const count = ++opened;
      return {
        response: ready(request, snapshot(count, 10)),
        close: () => {
          closed.push(count);
          if (count === 1) onFirstClose?.();
        },
      };
    },
  });
  const initial = await sdk.events.subscribe(["audio"], (message) => observed.push(message));
  if (!initial.ok) assert.fail(initial.error.message);
  onFirstClose = () => {
    nested = initial.value.reconnect();
  };
  const outer = await initial.value.reconnect();
  assert.ok(nested);
  assert.deepEqual(await nested, { ok: true, value: undefined });
  if (outer.ok) assert.fail("superseded reconnect cannot publish");
  assert.equal(outer.error.kind, "unavailable");
  assert.deepEqual(observed, [
    { ok: true, value: { type: "snapshot", snapshot: snapshot(1, 10) } },
    { ok: true, value: { type: "snapshot", snapshot: snapshot(2, 10) } },
  ]);
  initial.value.unsubscribe();
  assert.deepEqual(closed, [1, 2]);
});

test("an out-of-order older handshake closes without publishing over the newer lease", async () => {
  let finishOlder: (() => void) | undefined;
  let opened = 0;
  const closed: number[] = [];
  const observed: Result<EventDelivery>[] = [];
  const sdk = createGlintClient({
    request: async () => {
      throw new Error("not expected");
    },
    subscribe: (request) => {
      const count = ++opened;
      const port = {
        response: ready(request, snapshot(count, 10)),
        close: () => {
          closed.push(count);
        },
      };
      return count === 2
        ? new Promise((resolve) => {
            finishOlder = () => resolve(port);
          })
        : Promise.resolve(port);
    },
  });
  const initial = await sdk.events.subscribe(["audio"], (message) => observed.push(message));
  if (!initial.ok) assert.fail(initial.error.message);
  const older = initial.value.reconnect();
  await Promise.resolve();
  assert.ok(finishOlder);
  assert.deepEqual(await initial.value.reconnect(), { ok: true, value: undefined });
  finishOlder();
  const expired = await older;
  if (expired.ok) assert.fail("late handshake cannot reclaim ownership");
  assert.equal(expired.error.kind, "unavailable");
  assert.deepEqual(observed, [
    { ok: true, value: { type: "snapshot", snapshot: snapshot(1, 10) } },
    { ok: true, value: { type: "snapshot", snapshot: snapshot(3, 10) } },
  ]);
  initial.value.unsubscribe();
  assert.deepEqual(closed, [1, 2, 3]);
});

test("a malformed queued update reports the same typed failure to startup or reconnect and listener", async () => {
  const expected = { ok: false, error: { kind: "failure", message: "Malformed event delivery." } };
  for (const badAttempt of [1, 2]) {
    let opened = 0;
    let closed = 0;
    const failures: Result<EventDelivery>[] = [];
    const sdk = createGlintClient({
      request: async () => {
        throw new Error("not expected");
      },
      subscribe: async (request, deliver) => {
        if (++opened === badAttempt) deliver(update(request, 5, 101));
        return {
          response: ready(request, snapshot(1, 10)),
          close: () => {
            closed += 1;
          },
        };
      },
    });
    const first = await sdk.events.subscribe(["audio"], (message) => {
      if (!message.ok) failures.push(message);
    });
    let final: Result<unknown> = first;
    if (badAttempt === 2) {
      if (!first.ok) assert.fail(first.error.message);
      final = await first.value.reconnect();
      first.value.unsubscribe();
    }
    assert.deepEqual(failures, [expected]);
    assert.deepEqual(final, expected);
    assert.equal(closed, badAttempt);
  }
});
