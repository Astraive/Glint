// SDK-004: a dragged slider sends few writes, the last value arrives, and what
// is shown is what the host confirmed.
import assert from "node:assert/strict";
import test from "node:test";
import { createControlStore } from "../src/control-store.ts";
import { type AudioChange, createGlintClient, type Result } from "../src/index.ts";
import { createMockHost } from "../src/mock.ts";
import { WRITE_INTERVAL_MS } from "../src/writes.ts";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function open(
  tamper?: (value: Record<string, unknown>) => Record<string, unknown>,
  now: () => number = () => performance.now(),
) {
  const mock = createMockHost({
    capabilities: { "system.audio.read": "supported", "system.audio.write": "supported" },
    readings: [{ topic: "audio", percent: 10, muted: false }],
  });
  const writes: { at: number; change: AudioChange }[] = [];
  let held: Promise<void> = Promise.resolve();
  const client = createGlintClient({
    subscribe: (request, deliver) =>
      mock.bridge.subscribe?.(request, deliver) ?? Promise.reject(new Error("no ports")),
    async request(request) {
      if (request.method === "system.audio.set") {
        writes.push({ at: now(), change: request.params });
        await held;
      }
      const reply = (await mock.bridge.request(request)) as Record<string, unknown>;
      return tamper ? tamper(reply) : reply;
    },
  });
  const store = createControlStore(client, {
    topic: "audio",
    read: "system.audio.read",
    write: {
      capability: "system.audio.write",
      send: (glint, change: AudioChange) => glint.system.audio.set(change),
    },
  });
  const states: { percent: number | undefined; pending: AudioChange | null }[] = [];
  const stop = store.subscribe(() => {
    const now = store.getSnapshot();
    if ("value" in now) states.push({ percent: now.value.percent, pending: now.pending });
  });
  return {
    mock,
    store,
    stop,
    writes,
    states,
    hold: () => {
      let release = () => {};
      held = new Promise((resolve) => {
        release = resolve;
      });
      return release;
    },
  };
}

test("a burst becomes a few writes, one at a time, and the last value arrives", async (t) => {
  // The test's own clock, so that a busy computer changes nothing.
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let clock = 0;
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  const pass = async (ms: number) => {
    await settle();
    for (let step = 0; step < ms; step++) {
      clock += 1;
      t.mock.timers.tick(1);
      await settle();
    }
  };
  const { store, stop, writes, mock } = open(undefined, () => clock);
  await pass(5);
  const answers: Promise<Result<unknown>>[] = [];
  for (let step = 1; step <= 100; step++) {
    answers.push(store.write({ percent: step }));
    if (step % 10 === 0) await pass(10);
  }
  await pass(WRITE_INTERVAL_MS);
  const results = await Promise.all(answers);
  // The first at once, then one per interval while the slider moves, then the last.
  assert.deepEqual(
    writes.map(({ at }) => at),
    [5, 55, 105],
  );
  assert.deepEqual(writes.at(-1)?.change, { percent: 100 });
  assert.ok(results.every((result) => result.ok));
  const last = store.getSnapshot();
  assert.ok("value" in last && last.value.percent === 100 && last.pending === null);
  assert.equal(mock.requests.length, writes.length);
  stop();
});

test("a change is pending until the host confirms it, and then shows the real value", async () => {
  // This device only knows steps of 25.
  const { store, stop, hold } = open((reply) => {
    const value = reply.value as { percent?: number } | null;
    return value?.percent === undefined ? reply : { ...reply, value: { ...value, percent: 50 } };
  });
  await sleep(5);
  const release = hold();
  const answer = store.write({ percent: 60 });
  await sleep(5);
  const waiting = store.getSnapshot();
  assert.ok("value" in waiting);
  assert.equal(waiting.value.percent, 10, "not shown as done");
  assert.deepEqual(waiting.pending, { percent: 60 });
  release();
  assert.deepEqual(await answer, { ok: true, value: { topic: "audio", percent: 50, muted: false } });
  const done = store.getSnapshot();
  assert.ok("value" in done && done.value.percent === 50 && done.pending === null);
  stop();
});

test("a failed toggle goes back to the confirmed state and says why", async () => {
  const { store, stop, states, mock } = open();
  await sleep(5);
  mock.fail("system.audio.set", { kind: "failure", message: "The device refused." });
  const answer = await store.write({ muted: true });
  assert.equal(answer.ok, false);
  const after = store.getSnapshot();
  assert.ok("value" in after);
  assert.equal(after.value.muted, false);
  assert.equal(after.pending, null);
  assert.deepEqual(after.writeError, { kind: "failure", message: "The device refused." });
  assert.ok(states.every((state) => state.percent === 10));

  // The next change clears the error.
  mock.fail("system.audio.set");
  await store.write({ muted: true });
  const fixed = store.getSnapshot();
  assert.ok("value" in fixed && fixed.value.muted && fixed.writeError === null);
  stop();
});

test("losing the permission drops what was not sent yet", async () => {
  const { store, stop, writes, mock, hold } = open();
  await sleep(5);
  const release = hold();
  const first = store.write({ percent: 20 });
  const second = store.write({ percent: 30 });
  await sleep(5);
  mock.setCapability("system.audio.write", "permission-required");
  const state = store.getSnapshot();
  assert.ok(state.state === "read-only" && state.pending === null);
  const dropped = await second;
  assert.ok(!dropped.ok && dropped.error.kind === "permission-denied");
  release();
  assert.equal((await first).ok, false, "the host refuses it as well");
  await sleep(WRITE_INTERVAL_MS + 10);
  assert.equal(writes.length, 1);
  const last = store.getSnapshot();
  assert.ok("value" in last && last.value.percent === 10);
  stop();
});
