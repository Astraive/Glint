import { failed } from "./protocol.ts";
import type { BridgeError, Result } from "./types.ts";

/** The shortest time between two writes of one control. */
export const WRITE_INTERVAL_MS = 50;

interface Batch<Change, Value> {
  change: Change;
  readonly waiters: ((result: Result<Value>) => void)[];
}

/**
 * Coalesces the writes of one control, such as a slider that is dragged. One
 * write is under way at a time, at most one starts per interval, and what was
 * asked for meanwhile is merged into the next one, so the last value always
 * reaches the host. Nothing is retried.
 */
export function createWriter<Change extends object, Value>(options: {
  readonly send: (change: Change) => Promise<Result<Value>>;
  /** The host reported this value after a write. */
  readonly confirm: (value: Value) => void;
  /** `pending` or `error` changed. */
  readonly changed: () => void;
  readonly intervalMs?: number;
}) {
  const interval = options.intervalMs ?? WRITE_INTERVAL_MS;
  let sending: Batch<Change, Value> | null = null;
  let queued: Batch<Change, Value> | null = null;
  let error: BridgeError | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let resting = false;

  function rest(): void {
    resting = true;
    timer = setTimeout(() => {
      resting = false;
      advance();
    }, interval);
  }

  function advance(): void {
    if (sending || resting || !queued) return;
    const batch = queued;
    queued = null;
    sending = batch;
    rest();
    void options
      .send(batch.change)
      .catch(() => failed("failure", "The write could not be sent."))
      .then((result) => {
        if (sending === batch) {
          sending = null;
          error = result.ok ? null : result.error;
          if (result.ok) options.confirm(result.value);
          options.changed();
        }
        for (const done of batch.waiters) done(result);
        advance();
      });
  }

  return {
    /** What was asked for and is not confirmed yet. */
    pending: (): Change | null =>
      sending || queued ? ({ ...sending?.change, ...queued?.change } as Change) : null,
    /** Why the last write failed; cleared by the next one. */
    error: () => error,
    write(change: Change): Promise<Result<Value>> {
      error = null;
      const answer = new Promise<Result<Value>>((resolve) => {
        if (queued) {
          queued.change = { ...queued.change, ...change };
          queued.waiters.push(resolve);
        } else {
          queued = { change, waiters: [resolve] };
        }
      });
      advance();
      options.changed();
      return answer;
    },
    /** Drop what was not sent, and stop waiting for what was. */
    cancel(reason: BridgeError | null): void {
      clearTimeout(timer);
      resting = false;
      const dropped = queued;
      if (!dropped && !sending) return;
      queued = null;
      sending = null;
      error = reason;
      const result: Result<Value> = {
        ok: false,
        error: reason ?? { kind: "unavailable", message: "The control was released." },
      };
      for (const done of dropped?.waiters ?? []) done(result);
    },
  };
}
