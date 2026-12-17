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
  if (raw.ok === false && !Object.hasOwn(raw, "value") && isRecord(raw.error)) {
    const { kind, message } = raw.error;
    const known = bridgeErrorKinds.find((candidate) => candidate === kind);
    if (known !== undefined && typeof message === "string" && message.trim() !== "") {
      return failed(known, message);
    }
  }
  return failed("failure", "Malformed bridge result.");
}
