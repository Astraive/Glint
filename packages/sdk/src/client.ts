import { STANDARD_SURFACE_KINDS, SURFACE_LIMITS, type SurfaceKind } from "@glint/types";
import { decodeAvailability, isCapabilityId, subscribeCapabilities } from "./capabilities.ts";
import {
  type AudioChange,
  BRIDGE_VERSION,
  type Bridge,
  type BridgeOperation,
  type BridgeRequest,
  type ClientOptions,
  type EventReading,
  type GlintClient,
  type Result,
} from "./types.ts";
import { acknowledged, decodeResponse, failed, nextRequestId } from "./protocol.ts";
import { decodeReading, decodeSnapshot, normalizeTopics, subscribeEvents } from "./events.ts";
import { createThemeClient } from "./theme.ts";

const standardSurfaces = new Set<string>(STANDARD_SURFACE_KINDS);

function validSurface(id: string): boolean {
  if (standardSurfaces.has(id)) return true;
  if (!id.startsWith("custom:") || id.length > SURFACE_LIMITS.maxSurfaceIdLength) return false;
  const segments = id.slice("custom:".length).split(".");
  return (
    segments.length >= 2 && segments.every((segment) => /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(segment))
  );
}

function validAudioChange({ percent, muted }: AudioChange): boolean {
  return (
    (percent !== undefined || muted !== undefined) &&
    (percent === undefined || (Number.isInteger(percent) && percent >= 0 && percent <= 100)) &&
    (muted === undefined || typeof muted === "boolean")
  );
}

/** A write answers with the reading it led to, never with the request. */
function decodeResult<Topic extends "audio" | "brightness" | "workspaces">(
  topic: Topic,
  raw: unknown,
): Result<Extract<EventReading, { topic: Topic }>> {
  const reading = decodeReading(raw, [topic]);
  return reading?.topic === topic
    ? { ok: true, value: reading as Extract<EventReading, { topic: Topic }> }
    : failed("failure", "The host did not report the value after the change.");
}

/** Create a client over a host-supplied transport. Never retries a failed action. */
export function createGlintClient(bridge: Bridge, options: ClientOptions = {}): GlintClient {
  const timeoutMs = options.timeoutMs ?? 5000;
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 120_000) {
    throw new RangeError("The bridge timeout must be 1–120000 ms.");
  }

  async function request<T>(
    operation: BridgeOperation,
    decode: (value: unknown) => Result<T>,
  ): Promise<Result<T>> {
    const requestId = nextRequestId();
    const envelope: BridgeRequest = { version: BRIDGE_VERSION, requestId, ...operation };
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<Result<T>>((resolve) => {
      timer = setTimeout(
        () => resolve(failed("timeout", "No bridge reply before deadline.")),
        timeoutMs,
      );
    });
    try {
      const outcome = Promise.resolve()
        .then(() => bridge.request(envelope))
        .then(
          (raw) => decodeResponse(raw, requestId, decode),
          () => failed("unavailable", "Bridge transport unavailable."),
        );
      return await Promise.race([outcome, timeout]);
    } finally {
      clearTimeout(timer);
    }
  }

  const surface = (method: `surfaces.${"toggle" | "show" | "close"}`) => (id: SurfaceKind) =>
    typeof id === "string" && validSurface(id)
      ? request({ method, params: { id } }, acknowledged)
      : Promise.resolve(failed("unsupported", "Invalid surface ID."));

  return {
    theme: createThemeClient(bridge, request, timeoutMs),
    events: {
      snapshot: (requested) => {
        const topics = normalizeTopics(requested);
        return topics.ok
          ? request({ method: "events.snapshot", params: { topics: topics.value } }, (raw) =>
              decodeSnapshot(raw, topics.value),
            )
          : Promise.resolve(topics);
      },
      subscribe: (topics, listener) => subscribeEvents(bridge, topics, listener, timeoutMs),
    },
    capabilities: {
      get: (id) =>
        isCapabilityId(id)
          ? request({ method: "capabilities.get", params: { id } }, decodeAvailability)
          : Promise.resolve(failed("unsupported", "Unknown capability ID.")),
      subscribe: (ids, listener) => subscribeCapabilities(bridge, ids, listener, timeoutMs),
    },
    surfaces: {
      toggle: surface("surfaces.toggle"),
      show: surface("surfaces.show"),
      close: surface("surfaces.close"),
    },
    system: {
      audio: {
        set: (change) =>
          validAudioChange(change)
            ? request(
                {
                  method: "system.audio.set",
                  params: {
                    ...(change.percent === undefined ? {} : { percent: change.percent }),
                    ...(change.muted === undefined ? {} : { muted: change.muted }),
                  },
                },
                (raw) => decodeResult("audio", raw),
              )
            : Promise.resolve(failed("unsupported", "Supply a volume of 0–100 or a mute state.")),
      },
      brightness: {
        set: (percent) =>
          Number.isInteger(percent) && percent >= 0 && percent <= 100
            ? request({ method: "system.brightness.set", params: { percent } }, (raw) =>
                decodeResult("brightness", raw),
              )
            : Promise.resolve(failed("unsupported", "Supply a brightness of 0–100.")),
      },
      power: {
        sleep: () => request({ method: "system.power.sleep", params: {} }, acknowledged),
        shutDown: (options) =>
          request(
            {
              method: "system.power.shutdown",
              params: { restart: options?.restart === true },
            },
            acknowledged,
          ),
      },
    },
    desktop: {
      workspaces: {
        switchTo: (index) =>
          Number.isInteger(index) && index >= 1 && index <= 0xffff_ffff
            ? request({ method: "desktop.workspaces.switch", params: { index } }, (raw) =>
                decodeResult("workspaces", raw),
              )
            : Promise.resolve(failed("unsupported", "Workspaces are counted from 1.")),
      },
    },
  };
}
