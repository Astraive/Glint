import type {
  BridgeError,
  EventDelivery,
  EventReading,
  EventSubscription,
  EventTopic,
  GlintClient,
  Result,
} from "./types.ts";

type Reading<Topic extends EventTopic> = Extract<EventReading, { topic: Topic }>;

export type GlintReadingState<Topic extends EventTopic> =
  | { readonly state: "loading" }
  | { readonly state: "ready" | "read-only"; readonly value: Reading<Topic> }
  | { readonly state: "permission-denied" | "unavailable"; readonly error: BridgeError };

const loading = { state: "loading" } as const;

function matchesTopic<Topic extends EventTopic>(
  reading: EventReading,
  topic: Topic,
): reading is Reading<Topic> {
  return reading.topic === topic;
}

/** One portable external store for an observed provider topic. */
export function createReadingStore<Topic extends EventTopic>(
  client: GlintClient,
  topic: Topic,
  readyState: "ready" | "read-only",
) {
  let current: GlintReadingState<Topic> = loading;
  let generation = 0;
  let opening = false;
  let port: EventSubscription | undefined;
  const listeners = new Set<() => void>();

  function publish(next: GlintReadingState<Topic>): void {
    if (current === next) return;
    current = next;
    for (const listener of listeners) listener();
  }

  function publishError(error: BridgeError): void {
    publish({
      state: error.kind === "permission-denied" ? "permission-denied" : "unavailable",
      error,
    });
  }

  function receive(result: Result<EventDelivery>): void {
    if (!result.ok) {
      publishError(result.error);
      return;
    }
    const event = result.value;
    if (event.type === "update") {
      if (matchesTopic(event.event, topic)) publish({ state: readyState, value: event.event });
      return;
    }
    const value = event.snapshot.values.find((reading) => matchesTopic(reading, topic));
    if (value) {
      publish({ state: readyState, value });
    } else {
      publishError({ kind: "unavailable", message: "The host supplied no reading for this topic." });
    }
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
          ? client.events.subscribe([topic], (result) => {
              if (ownsAttempt()) receive(result);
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
          else publishError(result.error);
        },
        () => {
          if (!ownsAttempt()) return;
          opening = false;
          publishError({ kind: "unavailable", message: "The host event subscription failed." });
        },
      );
  }

  return {
    getSnapshot: () => current,
    getServerSnapshot: (): GlintReadingState<Topic> => loading,
    reconnect,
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
