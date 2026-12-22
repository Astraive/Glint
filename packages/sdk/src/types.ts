import type { CapabilityAvailability } from "@glint/types";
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

export type { CapabilityAvailability } from "@glint/types";

export interface RequestIdentity {
  readonly version: typeof BRIDGE_VERSION;
  readonly requestId: string;
}

/** Small, inert settings only; null is reserved for a missing key. */
export type ThemeSetting = string | number | boolean;

/** Host-observed rendering state, not a native capability or permission grant. */
export interface ThemeRuntimeContext {
  readonly platform: "windows" | "linux" | "macos" | "other";
  readonly scale: number;
  /** Host logical bounds; coordinates may be negative. */
  readonly bounds: {
    readonly x: number;
    readonly y: number;
    readonly width: number;
    readonly height: number;
  };
  readonly reducedMotion: boolean;
  readonly locale: string;
}

export interface ThemeClient {
  readonly storage: {
    get(key: string): Promise<Result<ThemeSetting | null>>;
    set(key: string, value: ThemeSetting): Promise<Result<void>>;
  };
  readonly context: { get(): Promise<Result<ThemeRuntimeContext>> };
}

export type BridgeOperation =
  | { readonly method: "capabilities.get"; readonly params: { readonly id: CapabilityId } }
  | { readonly method: "surfaces.toggle"; readonly params: { readonly id: SurfaceKind } }
  | { readonly method: "theme.storage.get"; readonly params: { readonly key: string } }
  | {
      readonly method: "theme.storage.set";
      readonly params: { readonly key: string; readonly value: ThemeSetting };
    }
  | { readonly method: "theme.context.get"; readonly params: Readonly<Record<string, never>> }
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
  /** Theme settings and context from the host-selected package scope. */
  readonly theme: ThemeClient;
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
