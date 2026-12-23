import type { BridgeError, BridgeSubscription, Result } from "./types.ts";

export type StoreState<Value> =
  | { readonly state: "loading" }
  | { readonly state: "ready"; readonly value: Value }
  | { readonly state: "permission-denied" | "unavailable"; readonly error: BridgeError };

export const loading = { state: "loading" } as const;

export function errorState(error: BridgeError) {
  return {
    state: error.kind === "permission-denied" ? "permission-denied" : "unavailable",
    error,
  } as const;
}

/**
 * One external store over one host subscription. The first observer opens it,
 * the last one releases it, and an error clears the value.
 */
export function createSubscriptionStore<Delivery, Value>(
  open: (listener: (delivery: Result<Delivery>) => void) => Promise<Result<BridgeSubscription>>,
  /** The value in a delivery; `undefined` when it has nothing for this store. */
  select: (delivery: Delivery) => Result<Value> | undefined,
) {
  let current: StoreState<Value> = loading;
  let generation = 0;
  let opening = false;
  let port: BridgeSubscription | undefined;
  const listeners = new Set<() => void>();

  function publish(next: StoreState<Value>): void {
    if (current === next) return;
    current = next;
    for (const listener of listeners) listener();
  }

  function receive(delivery: Result<Delivery>): void {
    const result = delivery.ok ? select(delivery.value) : delivery;
    if (result === undefined) return;
    publish(result.ok ? { state: "ready", value: result.value } : errorState(result.error));
  }

  function reconnect(): void {
    if (listeners.size === 0 || opening) return;
    const attempt = ++generation;
    const previous = port;
    port = undefined;
    opening = true;
    previous?.unsubscribe();
    const ownsAttempt = () => attempt === generation && listeners.size !== 0;
    if (!ownsAttempt()) return;
    publish(loading);
    if (!ownsAttempt()) return;

    void Promise.resolve()
      .then(() =>
        ownsAttempt()
          ? open((delivery) => {
              if (ownsAttempt()) receive(delivery);
            })
          : undefined,
      )
      .then(
        (result) => {
          if (!result) return;
          if (!ownsAttempt()) {
            if (result.ok) result.value.unsubscribe();
            return;
          }
          opening = false;
          if (result.ok) port = result.value;
          else publish(errorState(result.error));
        },
        () => {
          if (!ownsAttempt()) return;
          opening = false;
          publish(errorState({ kind: "unavailable", message: "The host subscription failed." }));
        },
      );
  }

  return {
    getSnapshot: () => current,
    getServerSnapshot: (): StoreState<Value> => loading,
    reconnect,
    /** A value the host confirmed in another way, such as the answer to a write. */
    accept(value: Value): void {
      if (current.state === "ready") publish({ state: "ready", value });
    },
    subscribe(notify: () => void): () => void {
      // Separate registrations even if the callbacks compare equal.
      const observer = () => notify();
      listeners.add(observer);
      if (listeners.size === 1) reconnect();
      return () => {
        if (!listeners.delete(observer) || listeners.size !== 0) return;
        generation++;
        opening = false;
        const previous = port;
        port = undefined;
        current = loading;
        previous?.unsubscribe();
      };
    },
  };
}
