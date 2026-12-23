import type {
  CapabilityAvailability,
  CapabilityId,
  EventDelivery,
  EventReading,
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

export type { CapabilityAvailability, CapabilityId, SurfaceKind } from "@glint/types";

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
  /** What the user allowed this theme. A usable one can still be refused later. */
  readonly grants: readonly CapabilityId[];
}

/** The active semantic design tokens, by token name (`text.primary`). */
export interface ThemeTokens {
  readonly scheme: "dark" | "light";
  readonly values: Readonly<Record<string, string>>;
}

/** The last value of a channel, or `null` when nothing was published yet. */
export type ChannelListener = (value: Result<ThemeSetting | null>) => void;

export interface ThemeClient {
  readonly storage: {
    get(key: string): Promise<Result<ThemeSetting | null>>;
    set(key: string, value: ThemeSetting): Promise<Result<void>>;
  };
  readonly context: { get(): Promise<Result<ThemeRuntimeContext>> };
  readonly tokens: { get(): Promise<Result<ThemeTokens>> };
  /** Values shared by the surfaces of this theme, passed on by the core. */
  readonly channels: {
    publish(channel: string, value: ThemeSetting): Promise<Result<void>>;
    subscribe(channel: string, listener: ChannelListener): Promise<Result<BridgeSubscription>>;
  };
}

type Reading<Topic extends EventTopic> = Extract<EventReading, { topic: Topic }>;
export type AudioReading = Reading<"audio">;
export type BrightnessReading = Reading<"brightness">;
export type WorkspacesReading = Reading<"workspaces">;

/** At least one of both. */
export interface AudioChange {
  /** Whole percent, 0 to 100. */
  readonly percent?: number;
  readonly muted?: boolean;
}

export interface ShutDownOptions {
  /** Start again afterwards. */
  readonly restart: boolean;
}

export interface CapabilityReading {
  readonly id: CapabilityId;
  readonly availability: CapabilityAvailability;
}

export type BridgeOperation =
  | { readonly method: "capabilities.get"; readonly params: { readonly id: CapabilityId } }
  | {
      readonly method: "surfaces.toggle" | "surfaces.show" | "surfaces.close";
      readonly params: { readonly id: SurfaceKind };
    }
  | { readonly method: "system.audio.set"; readonly params: AudioChange }
  | { readonly method: "desktop.workspaces.switch"; readonly params: { readonly index: number } }
  | { readonly method: "system.brightness.set"; readonly params: { readonly percent: number } }
  | {
      readonly method: "system.power.sleep";
      readonly params: Readonly<Record<string, never>>;
    }
  | { readonly method: "system.power.shutdown"; readonly params: ShutDownOptions }
  | { readonly method: "theme.storage.get"; readonly params: { readonly key: string } }
  | {
      readonly method: "theme.storage.set";
      readonly params: { readonly key: string; readonly value: ThemeSetting };
    }
  | {
      readonly method: "theme.context.get" | "theme.tokens.get";
      readonly params: Readonly<Record<string, never>>;
    }
  | {
      readonly method: "theme.channel.publish";
      readonly params: { readonly channel: string; readonly value: ThemeSetting };
    }
  | {
      readonly method: "events.snapshot";
      readonly params: { readonly topics: readonly EventTopic[] };
    };

export type BridgeRequest = RequestIdentity & BridgeOperation;

export type BridgeSubscriptionOperation =
  | {
      readonly method: "events.subscribe";
      readonly params: { readonly topics: readonly EventTopic[] };
    }
  | {
      readonly method: "capabilities.subscribe";
      readonly params: { readonly ids: readonly CapabilityId[] };
    }
  | {
      readonly method: "theme.channel.subscribe";
      readonly params: { readonly channel: string };
    };

export type BridgeSubscriptionRequest = RequestIdentity & BridgeSubscriptionOperation;

export interface BridgeSubscriptionPort {
  readonly response: unknown;
  /** Release the port and its provider interests. Must not throw. */
  close(): void;
}

export interface BridgeSubscription {
  /** Retire the current lease and emit the current state before any updates. */
  reconnect(): Promise<Result<void>>;
  /** Release the lease permanently. Additional calls are harmless. */
  unsubscribe(): void;
}

export type EventSubscription = BridgeSubscription;

/** Every observed capability, each time one of them changes. */
export type CapabilityListener = (readings: Result<readonly CapabilityReading[]>) => void;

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
  readonly capabilities: {
    get(id: CapabilityId): Promise<Result<CapabilityAvailability>>;
    subscribe(
      ids: readonly CapabilityId[],
      listener: CapabilityListener,
    ): Promise<Result<BridgeSubscription>>;
  };
  readonly surfaces: {
    toggle(id: SurfaceKind): Promise<Result<void>>;
    /** One that is shown stays shown. */
    show(id: SurfaceKind): Promise<Result<void>>;
    close(id: SurfaceKind): Promise<Result<void>>;
  };
  readonly system: {
    /** Answers with what the system reports after the change. */
    readonly audio: { set(change: AudioChange): Promise<Result<AudioReading>> };
    /** Whole percent, 0 to 100. */
    readonly brightness: { set(percent: number): Promise<Result<BrightnessReading>> };
    /** Ask the user first: unsaved work can be lost. */
    readonly power: {
      sleep(): Promise<Result<void>>;
      shutDown(options?: ShutDownOptions): Promise<Result<void>>;
    };
  };
  readonly desktop: {
    readonly workspaces: { switchTo(index: number): Promise<Result<WorkspacesReading>> };
  };
  readonly events: {
    snapshot(topics: readonly EventTopic[]): Promise<Result<EventSnapshot>>;
    subscribe(
      topics: readonly EventTopic[],
      listener: EventListener,
    ): Promise<Result<EventSubscription>>;
  };
}
