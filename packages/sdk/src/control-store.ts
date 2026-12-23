import type { CapabilityId } from "@glint/types";
import { createReadingStore, type Reading } from "./reading-store.ts";
import { access } from "./requirements.ts";
import { createSubscriptionStore, errorState, loading } from "./subscription-store.ts";
import type { BridgeError, CapabilityReading, EventTopic, GlintClient, Result } from "./types.ts";
import { createWriter } from "./writes.ts";

export type ControlState<Topic extends EventTopic, Change> =
  | { readonly state: "loading" }
  | {
      /** `read-only`: the value is real, but it cannot be changed from here. */
      readonly state: "ready" | "read-only";
      /** The last value the host confirmed, never one that was only asked for. */
      readonly value: Reading<Topic>;
      /** What was asked for and is not confirmed yet. */
      readonly pending: Change | null;
      /** Why the last change failed. */
      readonly writeError: BridgeError | null;
    }
  | { readonly state: "permission-denied" | "unavailable"; readonly error: BridgeError };

export interface ControlSpec<Topic extends EventTopic, Change extends object> {
  readonly topic: Topic;
  readonly read: CapabilityId | null;
  readonly write?: {
    readonly capability: CapabilityId;
    send(client: GlintClient, change: Change): Promise<Result<Reading<Topic>>>;
  };
}

export function createCapabilityStore(client: GlintClient, ids: readonly CapabilityId[]) {
  return createSubscriptionStore<readonly CapabilityReading[], readonly CapabilityReading[]>(
    (listener) => client.capabilities.subscribe(ids, listener),
    (value) => ({ ok: true, value }),
  );
}

/**
 * One value of the system with the capabilities that govern it. Losing a
 * capability takes the value or the control away at once, whatever the reading
 * says. A host that cannot report capabilities makes every control read-only.
 */
export function createControlStore<Topic extends EventTopic, Change extends object>(
  client: GlintClient,
  spec: ControlSpec<Topic, Change>,
) {
  type State = ControlState<Topic, Change>;
  const ids = [spec.read, spec.write?.capability].filter((id) => id !== null && id !== undefined);
  const reading = createReadingStore(client, spec.topic);
  const capabilities = ids.length > 0 ? createCapabilityStore(client, ids) : undefined;
  const listeners = new Set<() => void>();
  let release: (() => void) | undefined;
  let current: State = loading;
  let blocked = false;

  const accessTo = (id: CapabilityId) => {
    const known = capabilities?.getSnapshot();
    if (known?.state !== "ready") return undefined;
    const entry = known.value.find((candidate) => candidate.id === id);
    return entry && access(entry.availability);
  };

  /** Why the control cannot be used now, or `null`. */
  function refusal(): BridgeError | null {
    const write = spec.write && accessTo(spec.write.capability);
    if (write === "write") return null;
    return write === "permission-denied"
      ? { kind: "permission-denied", message: "The user has not allowed this change." }
      : { kind: "unavailable", message: "This value cannot be changed now." };
  }

  const writer = createWriter<Change, Reading<Topic>>({
    send: (change) => {
      const error = refusal();
      return error || !spec.write
        ? Promise.resolve({ ok: false, error: error ?? readOnly })
        : spec.write.send(client, change);
    },
    confirm: (value) => reading.accept(value),
    changed: () => update(),
  });

  function compute(): State {
    if (capabilities?.getSnapshot().state === "loading") return loading;
    const read = spec.read && accessTo(spec.read);
    if (read === "permission-denied" || read === "unavailable") {
      return errorState({
        kind: read,
        message:
          read === "permission-denied"
            ? "The user has not allowed this reading."
            : "The system does not offer this reading now.",
      });
    }
    const observed = reading.getSnapshot();
    if (observed.state !== "ready") return observed;
    return {
      state: spec.write && refusal() ? "read-only" : "ready",
      value: observed.value,
      pending: writer.pending(),
      writeError: writer.error(),
    };
  }

  function update(): void {
    let next = compute();
    if (next.state !== "ready" && writer.pending()) {
      writer.cancel(refusal() ?? { kind: "unavailable", message: "The value is gone." });
      next = compute();
    }
    // The host closes the port when the reading is no longer allowed.
    const read = spec.read && accessTo(spec.read);
    const nowBlocked = read === "permission-denied" || read === "unavailable";
    const back = blocked && !nowBlocked;
    blocked = nowBlocked;
    current = next;
    for (const listener of listeners) listener();
    if (back) reading.reconnect();
  }

  return {
    getSnapshot: () => current,
    getServerSnapshot: (): State => loading,
    reconnect(): void {
      capabilities?.reconnect();
      reading.reconnect();
    },
    /** Resolves with the value the host reports after the change. */
    write(change: Change): Promise<Result<Reading<Topic>>> {
      if (current.state === "ready" && spec.write) return writer.write(change);
      const error = "error" in current ? current.error : (refusal() ?? readOnly);
      return Promise.resolve({ ok: false, error });
    },
    subscribe(notify: () => void): () => void {
      const observer = () => notify();
      listeners.add(observer);
      if (listeners.size === 1) {
        const releases = [capabilities?.subscribe(update), reading.subscribe(update)];
        release = () => {
          for (const stop of releases) stop?.();
        };
      }
      return () => {
        if (!listeners.delete(observer) || listeners.size !== 0) return;
        release?.();
        release = undefined;
        writer.cancel(null);
        blocked = false;
        current = loading;
      };
    },
  };
}

const readOnly: BridgeError = { kind: "unsupported", message: "This value is read-only." };
