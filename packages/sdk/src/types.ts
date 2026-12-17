import type {
  CapabilityId,
  EventDelivery,
  EventSnapshot,
  EventTopic,
  SurfaceKind,
} from "@glint/types";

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

export interface RequestIdentity {
  readonly version: typeof BRIDGE_VERSION;
  readonly requestId: string;
}

export type BridgeOperation =
  | { readonly method: "capabilities.get"; readonly params: { readonly id: CapabilityId } }
  | { readonly method: "surfaces.toggle"; readonly params: { readonly id: SurfaceKind } }
  | {
      readonly method: "events.snapshot";
      readonly params: { readonly topics: readonly EventTopic[] };
    };

export type BridgeRequest = RequestIdentity & BridgeOperation;

export type BridgeSubscriptionRequest = RequestIdentity & {
  readonly method: "events.subscribe";
  readonly params: { readonly topics: readonly EventTopic[] };
};

export interface BridgeSubscriptionPort {
  readonly response: unknown;
  /** Release the port and its provider interests. Must not throw. */
  close(): void;
}

export interface EventSubscription {
  /** Retire the current lease and emit a new snapshot before any updates. */
  reconnect(): Promise<Result<void>>;
  /** Release the lease permanently. Additional calls are harmless. */
  unsubscribe(): void;
}

export type EventListener = (event: Result<EventDelivery>) => void;

export type { EventDelivery, EventReading, EventSnapshot, EventTopic } from "@glint/types";

/** A port owned by the host. Its reply is validated, not trusted by type assertion. */
export interface Bridge {
  request(request: BridgeRequest): Promise<unknown>;
  /** Open a fresh port and deliver messages scoped to that lease. */
  subscribe?(
    request: BridgeSubscriptionRequest,
    deliver: (raw: unknown) => void,
  ): Promise<BridgeSubscriptionPort>;
}

export interface ClientOptions {
  readonly timeoutMs?: number;
}

export interface GlintClient {
  readonly capabilities: { get(id: CapabilityId): Promise<Result<CapabilityAvailability>> };
  readonly surfaces: { toggle(id: SurfaceKind): Promise<Result<void>> };
  readonly events: {
    snapshot(topics: readonly EventTopic[]): Promise<Result<EventSnapshot>>;
    subscribe(
      topics: readonly EventTopic[],
      listener: EventListener,
    ): Promise<Result<EventSubscription>>;
  };
}
