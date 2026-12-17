import {
  CAPABILITY_AVAILABILITY_STATES,
  CAPABILITY_IDS,
  CAPABILITY_UNAVAILABLE_KINDS,
  STANDARD_SURFACE_KINDS,
  SURFACE_LIMITS,
} from "@glint/types";
import {
  BRIDGE_VERSION,
  type Bridge,
  type BridgeOperation,
  type BridgeRequest,
  type CapabilityAvailability,
  type ClientOptions,
  type GlintClient,
  type Result,
} from "./types.ts";
import { decodeResponse, failed, isRecord, nextRequestId } from "./protocol.ts";
import { decodeSnapshot, normalizeTopics, openSubscription } from "./events.ts";
import { createThemeClient } from "./theme.ts";

const capabilityIds = new Set<string>(CAPABILITY_IDS);
const standardSurfaces = new Set<string>(STANDARD_SURFACE_KINDS);
function decodeAvailability(value: unknown): Result<CapabilityAvailability> {
  if (isRecord(value)) {
    const state = CAPABILITY_AVAILABILITY_STATES.find((tag) => tag === value.state);
    if (state !== undefined) return { ok: true, value: { state } };
    if (value.state === "unavailable" && isRecord(value.reason)) {
      const { kind, detail } = value.reason;
      const known = CAPABILITY_UNAVAILABLE_KINDS.find((tag) => tag === kind);
      if (known !== undefined && typeof detail === "string" && detail.trim() !== "") {
        return { ok: true, value: { state: value.state, reason: { kind: known, detail } } };
      }
    }
  }
  return failed("failure", "Malformed capability availability.");
}

function validSurface(id: string): boolean {
  if (standardSurfaces.has(id)) return true;
  if (!id.startsWith("custom:") || id.length > SURFACE_LIMITS.maxSurfaceIdLength) return false;
  const segments = id.slice("custom:".length).split(".");
  return (
    segments.length >= 2 && segments.every((segment) => /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(segment))
  );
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

  return {
    theme: createThemeClient(request),
    events: {
      snapshot: (requested) => {
        const topics = normalizeTopics(requested);
        return topics.ok
          ? request({ method: "events.snapshot", params: { topics: topics.value } }, (raw) =>
              decodeSnapshot(raw, topics.value),
            )
          : Promise.resolve(topics);
      },
      subscribe: (topics, listener) => openSubscription(bridge, topics, listener, timeoutMs),
    },
    capabilities: {
      get: (id) =>
        capabilityIds.has(id)
          ? request({ method: "capabilities.get", params: { id } }, decodeAvailability)
          : Promise.resolve(failed("unsupported", "Unknown capability ID.")),
    },
    surfaces: {
      toggle: (id) =>
        typeof id === "string" && validSurface(id)
          ? request<void>({ method: "surfaces.toggle", params: { id } }, (value) =>
              value === null
                ? { ok: true, value: undefined }
                : failed("failure", "Malformed surface toggle reply."),
            )
          : Promise.resolve(failed("unsupported", "Invalid surface ID.")),
    },
  };
}
