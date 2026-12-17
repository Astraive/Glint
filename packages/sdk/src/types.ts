import type { CapabilityId, SurfaceKind } from "@glint/types";

export const BRIDGE_VERSION = 1;

/** Public failure families; an error is never an invented provider value. */
export const bridgeErrorKinds = [
  "unsupported",
  "permission-denied",
  "unavailable",
  "timeout",
  "failure",
] as const;

export interface BridgeError {
  readonly kind: (typeof bridgeErrorKinds)[number];
  readonly message: string;
}

export type Result<T> =
  | { readonly ok: true; readonly value: T }
  | { readonly ok: false; readonly error: BridgeError };

/** The host-projected capability availability, matching Rust's tagged wire shape. */
export type CapabilityAvailability =
  | { readonly state: "supported" | "read-only" | "permission-required" | "experimental" }
  | {
      readonly state: "unavailable";
      readonly reason: { readonly kind: string; readonly detail: string };
    };

export type BridgeRequest = {
  readonly version: typeof BRIDGE_VERSION;
  readonly requestId: string;
} & (
  | { readonly method: "capabilities.get"; readonly params: { readonly id: CapabilityId } }
  | { readonly method: "surfaces.toggle"; readonly params: { readonly id: SurfaceKind } }
);

/** A port owned by the host. Its reply is validated, not trusted by type assertion. */
export interface Bridge {
  request(request: BridgeRequest): Promise<unknown>;
}

export interface ClientOptions {
  readonly timeoutMs?: number;
}

export interface GlintClient {
  readonly capabilities: { get(id: CapabilityId): Promise<Result<CapabilityAvailability>> };
  readonly surfaces: { toggle(id: SurfaceKind): Promise<Result<void>> };
}
