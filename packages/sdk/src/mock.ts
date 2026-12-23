import type { CapabilityAvailability, CapabilityId } from "@glint/types";
import { failed } from "./protocol.ts";
import { access, TOPIC_CAPABILITIES, WRITE_CAPABILITIES } from "./requirements.ts";
import {
  type AudioChange,
  BRIDGE_VERSION,
  type Bridge,
  type BridgeError,
  type BridgeRequest,
  type BridgeSubscriptionRequest,
  type EventReading,
  type EventTopic,
  type Result,
  type ThemeRuntimeContext,
  type ThemeSetting,
  type ThemeTokens,
} from "./types.ts";

export interface MockHostOptions {
  /** Capabilities that are not named are unavailable. */
  readonly capabilities?: Partial<Record<CapabilityId, CapabilityAvailability["state"]>>;
  readonly readings?: readonly EventReading[];
  readonly context?: Partial<ThemeRuntimeContext>;
  readonly tokens?: ThemeTokens;
  /** The surfaces the theme declares. */
  readonly surfaces?: readonly string[];
}

interface Port {
  readonly request: BridgeSubscriptionRequest;
  readonly deliver: (raw: unknown) => void;
}

function availabilityOf(state: CapabilityAvailability["state"]): CapabilityAvailability {
  return state === "unavailable"
    ? { state, reason: { kind: "temporary-unavailable", detail: "Switched off in the mock." } }
    : { state };
}

/**
 * An in-memory host for tests and for looking at a theme without Glint. It
 * checks capabilities as the real one does, and changes nothing on the
 * computer.
 */
export function createMockHost(options: MockHostOptions = {}) {
  const capabilities = new Map(
    Object.entries(options.capabilities ?? {}).map(([id, state]) => [
      id as CapabilityId,
      availabilityOf(state),
    ]),
  );
  const readings = new Map<EventTopic, EventReading>(
    (options.readings ?? []).map((reading) => [reading.topic, reading]),
  );
  const storage = new Map<string, ThemeSetting>();
  const channels = new Map<string, ThemeSetting>();
  const ports = new Set<Port>();
  const failures = new Map<string, BridgeError>();
  const requests: BridgeRequest[] = [];
  const shown = new Set<string>();
  const power: ("sleep" | "shut-down" | "restart")[] = [];
  let sequence = 1;
  let connected = true;

  const available = (id: CapabilityId) => capabilities.get(id) ?? availabilityOf("unavailable");

  function denial(id: CapabilityId | null, wanted: "read" | "write"): BridgeError | undefined {
    if (id === null) return undefined;
    const allowed = access(available(id));
    if (allowed === "write" || allowed === wanted) return undefined;
    return allowed === "read"
      ? { kind: "unsupported", message: `${id} is read-only.` }
      : { kind: allowed, message: `${id} is ${allowed}.` };
  }

  function emit(port: Port, message: Record<string, unknown>): void {
    port.deliver({ version: BRIDGE_VERSION, requestId: port.request.requestId, ...message });
  }

  function close(port: Port, error?: BridgeError): void {
    if (ports.delete(port)) emit(port, { type: "closed", ...(error && { error }) });
  }

  function setReading(reading: EventReading): void {
    readings.set(reading.topic, reading);
    sequence += 1;
    for (const port of ports) {
      if (port.request.method !== "events.subscribe") continue;
      if (port.request.params.topics.includes(reading.topic)) {
        emit(port, { type: "update", sequence, event: reading });
      }
    }
  }

  const snapshot = (wanted: readonly EventTopic[]) => ({
    sequence,
    values: wanted.flatMap((topic) => readings.get(topic) ?? []),
  });
  const observed = (ids: readonly CapabilityId[]) =>
    ids.map((id) => ({ id, availability: available(id) }));
  const refused = (error: BridgeError) => ({ ok: false, error }) as const;
  const fine = (value: unknown) => ({ ok: true, value }) as const;

  function write(
    capability: CapabilityId,
    topic: EventTopic,
    change: (current: EventReading) => EventReading | undefined,
  ): Result<unknown> {
    const error = denial(capability, "write");
    if (error) return refused(error);
    const current = readings.get(topic);
    const next = current && change(current);
    if (!next) return failed("unavailable", `There is no ${topic} to change.`);
    setReading(next);
    return fine(next);
  }

  function answer(request: BridgeRequest | BridgeSubscriptionRequest): Result<unknown> {
    const failure = failures.get(request.method);
    if (failure) return refused(failure);
    switch (request.method) {
      case "capabilities.get":
        return fine(available(request.params.id));
      case "capabilities.subscribe":
        return fine(observed(request.params.ids));
      case "events.snapshot":
      case "events.subscribe": {
        for (const topic of request.params.topics) {
          const error = denial(TOPIC_CAPABILITIES[topic], "read");
          if (error) return refused(error);
        }
        return fine(snapshot(request.params.topics));
      }
      case "surfaces.toggle":
      case "surfaces.show":
      case "surfaces.close": {
        const { id } = request.params;
        if (!(options.surfaces ?? []).includes(id)) {
          return failed("permission-denied", "The theme does not declare this surface.");
        }
        if (request.method === "surfaces.show") shown.add(id);
        else if (request.method === "surfaces.close" || shown.has(id)) shown.delete(id);
        else shown.add(id);
        return fine(null);
      }
      case "system.power.sleep":
      case "system.power.shutdown": {
        const error = denial(WRITE_CAPABILITIES[request.method], "write");
        if (error) return refused(error);
        if (request.method === "system.power.sleep") power.push("sleep");
        else power.push(request.params.restart ? "restart" : "shut-down");
        return fine(null);
      }
      case "system.audio.set": {
        const change: AudioChange = request.params;
        return write(WRITE_CAPABILITIES["system.audio.set"], "audio", (current) =>
          current.topic === "audio"
            ? {
                topic: "audio",
                percent: change.percent ?? current.percent,
                muted: change.muted ?? current.muted,
              }
            : undefined,
        );
      }
      case "system.brightness.set": {
        const { percent } = request.params;
        return write(WRITE_CAPABILITIES["system.brightness.set"], "brightness", (current) =>
          current.topic === "brightness" ? { topic: "brightness", percent } : undefined,
        );
      }
      case "desktop.workspaces.switch": {
        const { index } = request.params;
        return write(WRITE_CAPABILITIES["desktop.workspaces.switch"], "workspaces", (current) =>
          current.topic === "workspaces" && index <= current.count
            ? { ...current, active: index }
            : undefined,
        );
      }
      case "theme.storage.get":
        return fine(storage.get(request.params.key) ?? null);
      case "theme.storage.set":
        storage.set(request.params.key, request.params.value);
        return fine(null);
      case "theme.context.get":
        return fine({
          platform: "other",
          scale: 1,
          bounds: { x: 0, y: 0, width: 1920, height: 1080 },
          reducedMotion: false,
          locale: "en-US",
          grants: [...capabilities.keys()].filter((id) => access(available(id)) === "write"),
          ...options.context,
        });
      case "theme.tokens.get":
        return fine(options.tokens ?? { scheme: "dark", values: {} });
      case "theme.channel.publish": {
        const { channel, value } = request.params;
        channels.set(channel, value);
        for (const port of ports) {
          const { method, params } = port.request;
          if (method === "theme.channel.subscribe" && params.channel === channel) {
            emit(port, { type: "value", value });
          }
        }
        return fine(null);
      }
      case "theme.channel.subscribe":
        return fine(channels.get(request.params.channel) ?? null);
    }
  }

  const bridge: Bridge = {
    async request(request) {
      if (!connected) throw new Error("The mock host is disconnected.");
      requests.push(request);
      return { version: BRIDGE_VERSION, requestId: request.requestId, ...answer(request) };
    },
    async subscribe(request, deliver) {
      if (!connected) throw new Error("The mock host is disconnected.");
      const port = { request, deliver };
      const result = answer(request);
      if (result.ok) ports.add(port);
      return {
        response: { version: BRIDGE_VERSION, requestId: request.requestId, ...result },
        close: () => ports.delete(port),
      };
    },
  };

  return {
    bridge,
    /** Every request that reached the host, oldest first. Subscriptions are not listed. */
    requests: requests as readonly BridgeRequest[],
    /** The surfaces that were shown and not hidden again. */
    shown: shown as ReadonlySet<string>,
    /** What was asked of the computer. The mock only writes it down. */
    power: power as readonly ("sleep" | "shut-down" | "restart")[],
    setReading,
    /** The device or the workspace manager went away. */
    removeReading(topic: EventTopic): void {
      readings.delete(topic);
      sequence += 1;
      for (const port of [...ports]) {
        if (port.request.method !== "events.subscribe") continue;
        if (port.request.params.topics.includes(topic)) {
          emit(port, { type: "snapshot", snapshot: snapshot(port.request.params.topics) });
        }
      }
    },
    /** A capability changed while the theme runs. Ports it no longer allows close. */
    setCapability(id: CapabilityId, state: CapabilityAvailability["state"]): void {
      capabilities.set(id, availabilityOf(state));
      for (const port of [...ports]) {
        const { method, params } = port.request;
        if (method === "capabilities.subscribe" && params.ids.includes(id)) {
          emit(port, { type: "capabilities", capabilities: observed(params.ids) });
        }
      }
      for (const port of [...ports]) {
        const { method, params } = port.request;
        if (method !== "events.subscribe") continue;
        const error = params.topics
          .map((topic) => denial(TOPIC_CAPABILITIES[topic], "read"))
          .find((found) => found !== undefined);
        if (error) close(port, error);
      }
    },
    /** Answer this method with an error until it is called without one. */
    fail(method: (BridgeRequest | BridgeSubscriptionRequest)["method"], error?: BridgeError): void {
      if (error) failures.set(method, error);
      else failures.delete(method);
    },
    /** The host went away; with `true` a new one is there. */
    connect(value: boolean): void {
      connected = value;
      if (!value) for (const port of [...ports]) close(port);
    },
  };
}

export type MockHost = ReturnType<typeof createMockHost>;
