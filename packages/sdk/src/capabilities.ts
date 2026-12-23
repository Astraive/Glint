import {
  CAPABILITY_AVAILABILITY_STATES,
  CAPABILITY_IDS,
  CAPABILITY_UNAVAILABLE_KINDS,
  type CapabilityAvailability,
  type CapabilityId,
} from "@glint/types";
import { failed, isRecord } from "./protocol.ts";
import { openSubscription, type SubscriptionSpec } from "./subscription.ts";
import type {
  Bridge,
  BridgeSubscription,
  CapabilityListener,
  CapabilityReading,
  Result,
} from "./types.ts";

const capabilityIds = new Set<string>(CAPABILITY_IDS);

export function isCapabilityId(id: unknown): id is CapabilityId {
  return typeof id === "string" && capabilityIds.has(id);
}

export function decodeAvailability(value: unknown): Result<CapabilityAvailability> {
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

function decodeReadings(
  raw: unknown,
  ids: readonly CapabilityId[],
): Result<readonly CapabilityReading[]> {
  const malformed = failed("failure", "Malformed capability readings.");
  if (!Array.isArray(raw) || raw.length !== ids.length) return malformed;
  const readings: CapabilityReading[] = [];
  for (const id of ids) {
    const reading = raw.find((entry) => isRecord(entry) && entry.id === id);
    const availability = decodeAvailability(isRecord(reading) ? reading.availability : undefined);
    if (!availability.ok) return malformed;
    readings.push({ id, availability: availability.value });
  }
  return { ok: true, value: readings };
}

function spec(ids: readonly CapabilityId[]): SubscriptionSpec<readonly CapabilityReading[]> {
  return {
    operation: { method: "capabilities.subscribe", params: { ids } },
    open: () => ({
      initial: (raw) => decodeReadings(raw, ids),
      next: (raw) =>
        raw.type === "capabilities"
          ? decodeReadings(raw.capabilities, ids)
          : failed("failure", "Malformed capability message."),
    }),
  };
}

export async function subscribeCapabilities(
  bridge: Bridge,
  ids: readonly CapabilityId[],
  listener: CapabilityListener,
  timeoutMs: number,
): Promise<Result<BridgeSubscription>> {
  if (
    !Array.isArray(ids) ||
    ids.length === 0 ||
    !ids.every(isCapabilityId) ||
    new Set(ids).size !== ids.length
  ) {
    return failed("unsupported", "Supply distinct known capability IDs.");
  }
  return openSubscription(bridge, spec([...ids]), listener, timeoutMs);
}
