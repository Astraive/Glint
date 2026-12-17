import { createContext, createElement, type ReactElement, type ReactNode, useContext } from "react";
import type { GlintClient } from "./types.ts";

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
