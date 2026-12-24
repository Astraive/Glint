import type { CapabilityId } from "@glint/types";
import {
  createContext,
  createElement,
  type ReactElement,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from "react";
import {
  type ControlSpec,
  type ControlState,
  createCapabilityStore,
  createControlStore,
} from "./control-store.ts";
import type { Reading } from "./reading-store.ts";
import { access, TOPIC_CAPABILITIES, WRITE_CAPABILITIES } from "./requirements.ts";
import { errorState, loading, type StoreState } from "./subscription-store.ts";
import type {
  AudioChange,
  AudioReading,
  BrightnessReading,
  EventTopic,
  GlintClient,
  Result,
  ThemeRuntimeContext,
  WorkspacesReading,
} from "./types.ts";

const GlintContext = createContext<GlintClient | null>(null);

export interface GlintProviderProps {
  readonly client: GlintClient;
  readonly children?: ReactNode;
}

/** Supply this React tree's existing host client without opening a bridge. */
export function GlintProvider({ client, children }: GlintProviderProps): ReactElement {
  return createElement(GlintContext.Provider, { value: client }, children);
}

/** Retrieve the current tree's client; context is not a capability grant. */
export function useGlint(): GlintClient {
  const client = useContext(GlintContext);
  if (client === null) throw new Error("useGlint must be used within a GlintProvider.");
  return client;
}

/** Ask the host again for the current state, not for an action. */
export interface Reconnect {
  readonly reconnect: () => void;
}

export type GlintReading<Topic extends EventTopic, Change = never> = ControlState<Topic, Change> &
  Reconnect;

function useControl<Topic extends EventTopic, Change extends object>(
  spec: ControlSpec<Topic, Change>,
) {
  const client = useGlint();
  const store = useMemo(() => createControlStore(client, spec), [client, spec]);
  const state = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getServerSnapshot);
  return { store, reading: { ...state, reconnect: store.reconnect } };
}

const clock: ControlSpec<"clock", never> = { topic: "clock", read: TOPIC_CAPABILITIES.clock };
const battery: ControlSpec<"battery", never> = {
  topic: "battery",
  read: TOPIC_CAPABILITIES.battery,
};
const brightness: ControlSpec<"brightness", { readonly percent: number }> = {
  topic: "brightness",
  read: TOPIC_CAPABILITIES.brightness,
  write: {
    capability: WRITE_CAPABILITIES["system.brightness.set"],
    send: (client, { percent }) => client.system.brightness.set(percent),
  },
};
const network: ControlSpec<"network", never> = {
  topic: "network",
  read: TOPIC_CAPABILITIES.network,
};
const audio: ControlSpec<"audio", AudioChange> = {
  topic: "audio",
  read: TOPIC_CAPABILITIES.audio,
  write: {
    capability: WRITE_CAPABILITIES["system.audio.set"],
    send: (client, change) => client.system.audio.set(change),
  },
};
const workspaces: ControlSpec<"workspaces", { readonly index: number }> = {
  topic: "workspaces",
  read: TOPIC_CAPABILITIES.workspaces,
  write: {
    capability: WRITE_CAPABILITIES["desktop.workspaces.switch"],
    send: (client, { index }) => client.desktop.workspaces.switchTo(index),
  },
};

/** Observe host-supplied time; never substitute the browser clock. */
export function useClock(): GlintReading<"clock"> {
  return useControl(clock).reading;
}

/** Observe battery data; a missing battery value stays unavailable. */
export function useBattery(): GlintReading<"battery"> {
  return useControl(battery).reading;
}

export type GlintBrightness = GlintReading<"brightness", { readonly percent: number }> & {
  /** Whole percent. Calls in quick succession are merged; the last one counts. */
  readonly setBrightness: (percent: number) => Promise<Result<BrightnessReading>>;
};

/** Observe the brightness of the display and, while `state` is `ready`, change it. */
export function useBrightness(): GlintBrightness {
  const { store, reading } = useControl(brightness);
  const setBrightness = useCallback((percent: number) => store.write({ percent }), [store]);
  return { ...reading, setBrightness };
}

/** Observe whether the computer is online. */
export function useNetwork(): GlintReading<"network"> {
  return useControl(network).reading;
}

export type GlintAudio = GlintReading<"audio", AudioChange> & {
  /** Whole percent. Calls in quick succession are merged; the last one counts. */
  readonly setVolume: (percent: number) => Promise<Result<AudioReading>>;
  readonly setMuted: (muted: boolean) => Promise<Result<AudioReading>>;
};

/** Observe the volume and, while `state` is `ready`, change it. */
export function useAudio(): GlintAudio {
  const { store, reading } = useControl(audio);
  const actions = useMemo(
    () => ({
      setVolume: (percent: number) => store.write({ percent }),
      setMuted: (muted: boolean) => store.write({ muted }),
    }),
    [store],
  );
  return { ...reading, ...actions };
}

export type GlintWorkspaces = GlintReading<"workspaces", { readonly index: number }> & {
  /** Workspaces are counted from 1. */
  readonly switchTo: (index: number) => Promise<Result<WorkspacesReading>>;
};

/** Observe the workspaces and, while `state` is `ready`, switch between them. */
export function useWorkspaces(): GlintWorkspaces {
  const { store, reading } = useControl(workspaces);
  const switchTo = useCallback((index: number) => store.write({ index }), [store]);
  return { ...reading, switchTo };
}

export type GlintState = ControlState<EventTopic, never>["state"];

export interface GlintCapabilities extends Reconnect {
  /** Of the question itself: `ready` once the host has answered. */
  readonly state: StoreState<never>["state"];
  /** What a control that needs `id` may do now. */
  readonly stateOf: (id: CapabilityId) => GlintState;
}

/** Follow capabilities. Name only those the surface needs. */
export function useCapabilities(...ids: readonly CapabilityId[]): GlintCapabilities {
  const client = useGlint();
  const key = ids.join(" ");
  const store = useMemo(
    () => createCapabilityStore(client, key.split(" ") as CapabilityId[]),
    [client, key],
  );
  const known = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getServerSnapshot);
  return {
    state: known.state,
    reconnect: store.reconnect,
    stateOf: (id) => {
      if (known.state !== "ready") return known.state;
      const entry = known.value.find((candidate) => candidate.id === id);
      if (!entry) return "unavailable";
      const allowed = access(entry.availability);
      return allowed === "write" ? "ready" : allowed === "read" ? "read-only" : allowed;
    },
  };
}

/** The host's runtime context; `reconnect` reads it again. */
export function useThemeContext(): StoreState<ThemeRuntimeContext> & Reconnect {
  const client = useGlint();
  const [state, setState] = useState<StoreState<ThemeRuntimeContext>>(loading);
  const [round, setRound] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `round` asks again.
  useEffect(() => {
    let live = true;
    setState(loading);
    void client.theme.context.get().then((result) => {
      if (!live) return;
      setState(result.ok ? { state: "ready", value: result.value } : errorState(result.error));
    });
    return () => {
      live = false;
    };
  }, [client, round]);
  const reconnect = useCallback(() => setRound((n) => n + 1), []);
  return { ...state, reconnect };
}

export type { Reading, StoreState };
