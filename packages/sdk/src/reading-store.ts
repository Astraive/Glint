import { createSubscriptionStore } from "./subscription-store.ts";
import type { EventDelivery, EventReading, EventTopic, GlintClient } from "./types.ts";

export type Reading<Topic extends EventTopic> = Extract<EventReading, { topic: Topic }>;

function matchesTopic<Topic extends EventTopic>(
  reading: EventReading,
  topic: Topic,
): reading is Reading<Topic> {
  return reading.topic === topic;
}

/** One portable external store for an observed provider topic. */
export function createReadingStore<Topic extends EventTopic>(client: GlintClient, topic: Topic) {
  return createSubscriptionStore<EventDelivery, Reading<Topic>>(
    (listener) => client.events.subscribe([topic], listener),
    (delivery) => {
      if (delivery.type === "update") {
        return matchesTopic(delivery.event, topic)
          ? { ok: true, value: delivery.event }
          : undefined;
      }
      const value = delivery.snapshot.values.find((reading) => matchesTopic(reading, topic));
      return value
        ? { ok: true, value }
        : {
            ok: false,
            error: {
              kind: "unavailable",
              message: "The host supplied no reading for this topic.",
            },
          };
    },
  );
}
