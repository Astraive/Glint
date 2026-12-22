import {
  createContext,
  createElement,
  type ReactElement,
  type ReactNode,
  useContext,
  useMemo,
  useSyncExternalStore,
} from "react";
import { createReadingStore, type GlintReadingState } from "./reading-store.ts";
import type { EventTopic, GlintClient } from "./types.ts";

export type { GlintReadingState } from "./reading-store.ts";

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

export type GlintReading<Topic extends EventTopic> = GlintReadingState<Topic> & {
  /** Request a fresh read subscription, not a provider action. */
  readonly reconnect: () => void;
};

function useReading<Topic extends EventTopic>(
  topic: Topic,
  readyState: "ready" | "read-only",
): GlintReading<Topic> {
  const client = useGlint();
  const store = useMemo(
    () => createReadingStore(client, topic, readyState),
    [client, topic, readyState],
  );
  const reading = useSyncExternalStore(
    store.subscribe,
    store.getSnapshot,
    store.getServerSnapshot,
  );
  return { ...reading, reconnect: store.reconnect };
}

/** Observe host-supplied time; never substitute the browser clock. */
export function useClock(): GlintReading<"clock"> {
  return useReading("clock", "ready");
}

/** Observe current audio values without inferring or performing writes. */
export function useAudio(): GlintReading<"audio"> {
  return useReading("audio", "read-only");
}

/** Observe battery data; a missing battery value stays unavailable. */
export function useBattery(): GlintReading<"battery"> {
  return useReading("battery", "ready");
}

/** Observe the normalized workspace reading, without switch controls. */
export function useWorkspaces(): GlintReading<"workspaces"> {
  return useReading("workspaces", "read-only");
}
