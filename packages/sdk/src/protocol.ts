import { BRIDGE_VERSION, type BridgeError, type Result, bridgeErrorKinds } from "./types.ts";

let requestSequence = 0n;

export function nextRequestId(): string {
  return `sdk-${++requestSequence}`;
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function failed(
  kind: BridgeError["kind"],
  message: string,
): { readonly ok: false; readonly error: BridgeError } {
  return { ok: false, error: { kind, message } };
}

/** An error the host sent, or `undefined` when it is not one. */
export function decodeError(raw: unknown): BridgeError | undefined {
  if (!isRecord(raw)) return undefined;
  const kind = bridgeErrorKinds.find((candidate) => candidate === raw.kind);
  return kind !== undefined && typeof raw.message === "string" && raw.message.trim() !== ""
    ? { kind, message: raw.message }
    : undefined;
}

/** The host answers an action that has no result with `null`. */
export function acknowledged(value: unknown): Result<void> {
  return value === null
    ? { ok: true, value: undefined }
    : failed("failure", "Malformed bridge acknowledgement.");
}

export function decodeResponse<T>(
  raw: unknown,
  id: string,
  decode: (value: unknown) => Result<T>,
): Result<T> {
  if (!isRecord(raw) || raw.version !== BRIDGE_VERSION || raw.requestId !== id) {
    return failed("failure", "Invalid bridge response envelope.");
  }
  if (raw.ok === true && Object.hasOwn(raw, "value") && !Object.hasOwn(raw, "error")) {
    return decode(raw.value);
  }
  if (raw.ok === false && !Object.hasOwn(raw, "value")) {
    const error = decodeError(raw.error);
    if (error) return { ok: false, error };
  }
  return failed("failure", "Malformed bridge result.");
}
