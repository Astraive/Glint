import { EVENT_TOPICS, type EventReading, type EventSnapshot, type EventTopic } from "@glint/types";
import { failed, isRecord } from "./protocol.ts";
import { openSubscription, type SubscriptionSpec } from "./subscription.ts";
import type { Bridge, EventDelivery, EventListener, EventSubscription, Result } from "./types.ts";

const knownTopics = new Set<string>(EVENT_TOPICS);

export function normalizeTopics(requested: readonly EventTopic[]): Result<readonly EventTopic[]> {
  if (
    !Array.isArray(requested) ||
    requested.length === 0 ||
    requested.length > EVENT_TOPICS.length ||
    ![...requested].every((topic) => knownTopics.has(topic)) ||
    new Set(requested).size !== requested.length
  ) {
    return failed("unsupported", "Supply distinct supported event topics.");
  }
  return { ok: true, value: [...requested] };
}

function integer(
  raw: unknown,
  min = Number.MIN_SAFE_INTEGER,
  max = Number.MAX_SAFE_INTEGER,
): raw is number {
  return typeof raw === "number" && Number.isSafeInteger(raw) && raw >= min && raw <= max;
}

export function decodeReading(raw: unknown, topics: readonly EventTopic[]): EventReading | undefined {
  if (!isRecord(raw)) return undefined;
  switch (raw.topic) {
    case "audio":
      if (
        topics.includes(raw.topic) &&
        integer(raw.percent, 0, 100) &&
        typeof raw.muted === "boolean"
      )
        return { topic: raw.topic, percent: raw.percent, muted: raw.muted };
      break;
    case "battery":
      if (
        topics.includes(raw.topic) &&
        integer(raw.percent, 0, 100) &&
        typeof raw.charging === "boolean"
      )
        return { topic: raw.topic, percent: raw.percent, charging: raw.charging };
      break;
    case "brightness":
      if (topics.includes(raw.topic) && integer(raw.percent, 0, 100))
        return { topic: raw.topic, percent: raw.percent };
      break;
    case "clock":
      if (topics.includes(raw.topic) && integer(raw.unixSeconds))
        return { topic: raw.topic, unixSeconds: raw.unixSeconds };
      break;
    case "network":
      if (topics.includes(raw.topic) && typeof raw.online === "boolean")
        return { topic: raw.topic, online: raw.online };
      break;
    case "workspaces":
      if (
        topics.includes(raw.topic) &&
        integer(raw.count, 1, 0xffff_ffff) &&
        integer(raw.active, 1, raw.count)
      )
        return { topic: raw.topic, count: raw.count, active: raw.active };
  }
  return undefined;
}

export function decodeSnapshot(raw: unknown, topics: readonly EventTopic[]): Result<EventSnapshot> {
  if (
    !isRecord(raw) ||
    !integer(raw.sequence, 0) ||
    !Array.isArray(raw.values) ||
    raw.values.length > topics.length
  )
    return failed("failure", "Malformed event snapshot.");
  const values: EventReading[] = [];
  const seen = new Set<EventTopic>();
  for (const value of raw.values) {
    const sample = decodeReading(value, topics);
    if (!sample || seen.has(sample.topic)) return failed("failure", "Malformed snapshot reading.");
    seen.add(sample.topic);
    values.push(sample);
  }
  return { ok: true, value: { sequence: raw.sequence, values } };
}

/** Each lease starts from a snapshot; whatever is older than its watermark is dropped. */
function eventSpec(topics: readonly EventTopic[]): SubscriptionSpec<EventDelivery> {
  return {
    operation: { method: "events.subscribe", params: { topics } },
    open() {
      let sequence = -1;
      const snapshot = (raw: unknown): Result<EventDelivery> | undefined => {
        const fresh = decodeSnapshot(raw, topics);
        if (!fresh.ok) return fresh;
        if (fresh.value.sequence < sequence) return undefined;
        sequence = fresh.value.sequence;
        return { ok: true, value: { type: "snapshot", snapshot: fresh.value } };
      };
      return {
        initial: (raw) => snapshot(raw) ?? failed("failure", "Malformed event snapshot."),
        next(raw) {
          if (raw.type === "snapshot") return snapshot(raw.snapshot);
          if (raw.type === "update" && integer(raw.sequence, 0)) {
            if (raw.sequence <= sequence) return undefined;
            const event = decodeReading(raw.event, topics);
            if (event) {
              sequence = raw.sequence;
              return { ok: true, value: { type: "update", sequence, event } };
            }
          }
          return failed("failure", "Malformed event delivery.");
        },
      };
    },
  };
}

export async function subscribeEvents(
  bridge: Bridge,
  requested: readonly EventTopic[],
  listener: EventListener,
  timeoutMs: number,
): Promise<Result<EventSubscription>> {
  const topics = normalizeTopics(requested);
  if (!topics.ok) return topics;
  return openSubscription(bridge, eventSpec(topics.value), listener, timeoutMs);
}
