import { createGlintClient } from "./client.ts";
import { isRecord } from "./protocol.ts";
import {
  BRIDGE_VERSION,
  type Bridge,
  type BridgeSubscriptionPort,
  type ClientOptions,
  type GlintClient,
} from "./types.ts";

/**
 * What a Glint host puts on the page before any theme code runs, as
 * `window.glintHost`. Both directions carry JSON text.
 */
export interface HostPort {
  post(text: string): void;
  onmessage: ((text: string) => void) | null;
}

/** Speak the bridge protocol over a host port. */
export function createHostBridge(port: HostPort): Bridge {
  const answers = new Map<string, (raw: unknown) => void>();
  const deliveries = new Map<string, (raw: unknown) => void>();

  port.onmessage = (text) => {
    let message: unknown;
    try {
      message = JSON.parse(text);
    } catch {
      return;
    }
    if (!isRecord(message) || typeof message.requestId !== "string") return;
    const id = message.requestId;
    if ("type" in message) {
      deliveries.get(id)?.(message);
      return;
    }
    const answer = answers.get(id);
    answers.delete(id);
    answer?.(message);
  };

  function send(request: { readonly requestId: string }): Promise<unknown> {
    return new Promise((resolve, reject) => {
      answers.set(request.requestId, resolve);
      try {
        port.post(JSON.stringify(request));
      } catch (error) {
        answers.delete(request.requestId);
        reject(error);
      }
    });
  }

  return {
    request: send,
    async subscribe(request, deliver): Promise<BridgeSubscriptionPort> {
      const { requestId } = request;
      deliveries.set(requestId, deliver);
      const response = await send(request).catch((error: unknown) => {
        deliveries.delete(requestId);
        throw error;
      });
      return {
        response,
        close() {
          if (!deliveries.delete(requestId)) return;
          try {
            port.post(
              JSON.stringify({
                version: BRIDGE_VERSION,
                requestId,
                method: "subscription.close",
                params: {},
              }),
            );
          } catch {
            // The host is gone, and its subscriptions with it.
          }
        },
      };
    },
  };
}

/**
 * The client of the host that shows this page. Outside a Glint host, for
 * example in an ordinary browser, every call answers `unavailable`.
 */
export function connectGlint(options?: ClientOptions): GlintClient {
  const { glintHost } = globalThis as { glintHost?: HostPort };
  const bridge: Bridge = glintHost
    ? createHostBridge(glintHost)
    : {
        request: () => Promise.reject(new Error("This page is not shown by Glint.")),
        subscribe: () => Promise.reject(new Error("This page is not shown by Glint.")),
      };
  return createGlintClient(bridge, options);
}
