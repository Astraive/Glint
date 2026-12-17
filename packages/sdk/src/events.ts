import { EVENT_TOPICS, type EventReading, type EventSnapshot, type EventTopic } from "@glint/types";
import {
  BRIDGE_VERSION,
  type Bridge,
  type BridgeSubscriptionPort,
  type BridgeSubscriptionRequest,
  type EventDelivery,
  type EventListener,
  type EventSubscription,
  type Result,
} from "./types.ts";
import { decodeResponse, failed, isRecord, nextRequestId } from "./protocol.ts";

const maxEarlyMessages = 64;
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

function reading(raw: unknown, topics: readonly EventTopic[]): EventReading | undefined {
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
    const sample = reading(value, topics);
    if (!sample || seen.has(sample.topic)) return failed("failure", "Malformed snapshot reading.");
    seen.add(sample.topic);
    values.push(sample);
  }
  return { ok: true, value: { sequence: raw.sequence, values } };
}

interface Lease {
  readonly request: BridgeSubscriptionRequest;
  readonly early: unknown[];
  overflow: boolean;
  initializing: boolean;
  port?: BridgeSubscriptionPort;
  sequence?: number;
  terminal?: ReturnType<typeof failed>;
}

export async function openSubscription(
  bridge: Bridge,
  requested: readonly EventTopic[],
  listener: EventListener,
  timeoutMs: number,
): Promise<Result<EventSubscription>> {
  const topics = normalizeTopics(requested);
  if (!topics.ok) return topics;
  const allowedTopics = topics.value;
  const opener = bridge.subscribe?.bind(bridge);
  if (!opener) return failed("unsupported", "Event subscriptions are unavailable on this bridge.");

  const openPort = opener;

  let active: Lease | undefined;
  let disposed = false;

  function emit(event: Result<EventDelivery>): void {
    try {
      listener(event);
    } catch {
      // A UI listener must not poison transport bookkeeping or block cleanup.
    }
  }

  function release(lease: Lease): void {
    if (active === lease) active = undefined;
    const port = lease.port;
    delete lease.port;
    lease.early.length = 0;
    port?.close();
  }

  function retire(error: ReturnType<typeof failed>, lease: Lease): void {
    lease.terminal = error;
    release(lease);
    if (!disposed) emit(error);
  }

  function receive(lease: Lease, raw: unknown): void {
    if (active !== lease) return;
    if (!lease.initializing) {
      forward(lease, raw);
    } else if (lease.early.length === maxEarlyMessages) {
      lease.overflow = true;
    } else {
      lease.early.push(raw);
    }
  }

  function forward(lease: Lease, raw: unknown): void {
    if (active !== lease || lease.sequence === undefined) return;

    if (
      !isRecord(raw) ||
      raw.version !== BRIDGE_VERSION ||
      raw.requestId !== lease.request.requestId
    ) {
      retire(failed("failure", "Invalid subscription message."), lease);
      return;
    }
    if (raw.type === "closed") {
      retire(failed("unavailable", "Event bridge disconnected."), lease);
      return;
    }
    if (raw.type === "snapshot") {
      const fresh = decodeSnapshot(raw.snapshot, allowedTopics);
      if (!fresh.ok) {
        retire(fresh, lease);
        return;
      }
      if (fresh.value.sequence < lease.sequence) return;
      lease.sequence = fresh.value.sequence;
      emit({ ok: true, value: { type: "snapshot", snapshot: fresh.value } });
      return;
    }
    if (raw.type === "update" && integer(raw.sequence, 0)) {
      if (raw.sequence <= lease.sequence) return;
      const sample = reading(raw.event, allowedTopics);
      if (sample) {
        lease.sequence = raw.sequence;
        emit({ ok: true, value: { type: "update", sequence: raw.sequence, event: sample } });
        return;
      }
    }
    retire(failed("failure", "Malformed event delivery."), lease);
  }

  async function reconnect(): Promise<Result<void>> {
    if (disposed) return failed("unavailable", "Subscription is already released.");
    const previous = active;
    const lease: Lease = {
      request: {
        version: BRIDGE_VERSION,
        requestId: nextRequestId(),
        method: "events.subscribe",
        params: { topics: allowedTopics },
      },
      early: [],
      overflow: false,
      initializing: true,
    };
    // Claim this generation before the previous port invokes host code.
    // A nested reconnect or unsubscribe from close() can take it away.
    active = lease;
    if (previous) release(previous);
    const ownsLease = () => !disposed && active === lease;
    if (!ownsLease()) return failed("unavailable", "Subscription was replaced or released.");

    let timer: ReturnType<typeof setTimeout> | undefined;
    const deadline = new Promise<Result<EventSnapshot>>((resolve) => {
      timer = setTimeout(
        () => resolve(failed("timeout", "Subscription handshake timed out.")),
        timeoutMs,
      );
    });
    const opening = (async (): Promise<Result<EventSnapshot>> => {
      // Let a synchronous unsubscribe/replacement avoid opening a stale port.
      await Promise.resolve();
      if (!ownsLease()) return failed("unavailable", "Subscription was replaced or released.");
      let port: BridgeSubscriptionPort;
      try {
        port = await openPort(lease.request, (raw) => receive(lease, raw));
      } catch {
        return failed("unavailable", "Event bridge transport unavailable.");
      }
      if (!ownsLease()) {
        port.close();
        return failed("unavailable", "Subscription was replaced or released.");
      }
      lease.port = port;
      return decodeResponse(port.response, lease.request.requestId, (raw) =>
        decodeSnapshot(raw, allowedTopics),
      );
    })();
    let initial: Result<EventSnapshot>;
    try {
      initial = await Promise.race([opening, deadline]);
    } finally {
      clearTimeout(timer);
    }
    if (!initial.ok || !ownsLease() || lease.overflow) {
      release(lease);
      if (!initial.ok) return initial;
      return lease.overflow
        ? failed("failure", "Too many events before the first snapshot.")
        : failed("unavailable", "Subscription was replaced or released.");
    }
    lease.sequence = initial.value.sequence;
    emit({ ok: true, value: { type: "snapshot", snapshot: initial.value } });
    let processed = 0;
    while (ownsLease() && !lease.overflow && lease.early.length > 0) {
      if (processed === maxEarlyMessages) {
        lease.overflow = true;
        break;
      }
      processed += 1;
      forward(lease, lease.early.shift());
    }
    lease.initializing = false;
    if (lease.terminal) return lease.terminal;
    if (ownsLease() && lease.overflow) {
      const error = failed("failure", "Too many events before initialization completed.");
      retire(error, lease);
      return error;
    }
    return ownsLease()
      ? { ok: true, value: undefined }
      : failed("unavailable", "Subscription closed before initialization completed.");
  }

  const first = await reconnect();
  if (!first.ok) return first;
  return {
    ok: true,
    value: {
      reconnect,
      unsubscribe: () => {
        disposed = true;
        if (active) release(active);
      },
    },
  };
}
