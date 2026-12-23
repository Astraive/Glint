import { decodeError, decodeResponse, failed, isRecord, nextRequestId } from "./protocol.ts";
import {
  BRIDGE_VERSION,
  type Bridge,
  type BridgeSubscription,
  type BridgeSubscriptionOperation,
  type BridgeSubscriptionPort,
  type BridgeSubscriptionRequest,
  type Result,
} from "./types.ts";

const maxEarlyMessages = 64;

/** Reads the messages of one lease. */
interface LeaseDecoder<Delivery> {
  /** The host's first answer: the current state. */
  initial(value: unknown): Result<Delivery>;
  /** A later message. `undefined` drops it; an error ends the lease. */
  next(message: Record<string, unknown>): Result<Delivery> | undefined;
}

export interface SubscriptionSpec<Delivery> {
  readonly operation: BridgeSubscriptionOperation;
  /** A fresh decoder for each lease. */
  open(): LeaseDecoder<Delivery>;
}

interface Lease<Delivery> {
  readonly request: BridgeSubscriptionRequest;
  readonly early: unknown[];
  overflow: boolean;
  initializing: boolean;
  port?: BridgeSubscriptionPort;
  readonly decoder: LeaseDecoder<Delivery>;
  terminal?: ReturnType<typeof failed>;
}

/** Open a host port and keep one lease of it alive until it is released. */
export async function openSubscription<Delivery>(
  bridge: Bridge,
  spec: SubscriptionSpec<Delivery>,
  listener: (delivery: Result<Delivery>) => void,
  timeoutMs: number,
): Promise<Result<BridgeSubscription>> {
  const opener = bridge.subscribe?.bind(bridge);
  if (!opener) return failed("unsupported", "Subscriptions are unavailable on this bridge.");

  const openPort = opener;

  let active: Lease<Delivery> | undefined;
  let disposed = false;

  function emit(event: Result<Delivery>): void {
    try {
      listener(event);
    } catch {
      // A UI listener must not poison transport bookkeeping or block cleanup.
    }
  }

  function release(lease: Lease<Delivery>): void {
    if (active === lease) active = undefined;
    const port = lease.port;
    delete lease.port;
    lease.early.length = 0;
    port?.close();
  }

  function retire(error: ReturnType<typeof failed>, lease: Lease<Delivery>): void {
    lease.terminal = error;
    release(lease);
    if (!disposed) emit(error);
  }

  function receive(lease: Lease<Delivery>, raw: unknown): void {
    if (active !== lease) return;
    if (!lease.initializing) {
      forward(lease, raw);
    } else if (lease.early.length === maxEarlyMessages) {
      lease.overflow = true;
    } else {
      lease.early.push(raw);
    }
  }

  function forward(lease: Lease<Delivery>, raw: unknown): void {
    if (active !== lease) return;

    if (
      !isRecord(raw) ||
      raw.version !== BRIDGE_VERSION ||
      raw.requestId !== lease.request.requestId
    ) {
      retire(failed("failure", "Invalid subscription message."), lease);
      return;
    }
    if (raw.type === "closed") {
      const error = decodeError(raw.error);
      retire(
        error ? { ok: false, error } : failed("unavailable", "The host closed the subscription."),
        lease,
      );
      return;
    }
    const delivery = lease.decoder.next(raw);
    if (delivery === undefined) return;
    if (delivery.ok) emit(delivery);
    else retire(delivery, lease);
  }

  async function reconnect(): Promise<Result<void>> {
    if (disposed) return failed("unavailable", "Subscription is already released.");
    const previous = active;
    const lease: Lease<Delivery> = {
      request: {
        version: BRIDGE_VERSION,
        requestId: nextRequestId(),
        ...spec.operation,
      },
      decoder: spec.open(),
      early: [],
      overflow: false,
      initializing: true,
    };
    // Claim this generation before the previous port invokes host code.
    // A nested reconnect or unsubscribe from close() can take it away.
    active = lease;
    if (previous) release(previous);
    const ownsLease = () => !disposed && active === lease;
    if (!ownsLease()) return failed("unavailable", "Subscription was replaced or released.");

    let timer: ReturnType<typeof setTimeout> | undefined;
    const deadline = new Promise<Result<Delivery>>((resolve) => {
      timer = setTimeout(
        () => resolve(failed("timeout", "Subscription handshake timed out.")),
        timeoutMs,
      );
    });
    const opening = (async (): Promise<Result<Delivery>> => {
      // Let a synchronous unsubscribe/replacement avoid opening a stale port.
      await Promise.resolve();
      if (!ownsLease()) return failed("unavailable", "Subscription was replaced or released.");
      let port: BridgeSubscriptionPort;
      try {
        port = await openPort(lease.request, (raw) => receive(lease, raw));
      } catch {
        return failed("unavailable", "Bridge transport unavailable.");
      }
      if (!ownsLease()) {
        port.close();
        return failed("unavailable", "Subscription was replaced or released.");
      }
      lease.port = port;
      return decodeResponse(port.response, lease.request.requestId, lease.decoder.initial);
    })();
    let initial: Result<Delivery>;
    try {
      initial = await Promise.race([opening, deadline]);
    } finally {
      clearTimeout(timer);
    }
    if (!initial.ok || !ownsLease() || lease.overflow) {
      release(lease);
      if (!initial.ok) return initial;
      return lease.overflow
        ? failed("failure", "Too many events before the first snapshot.")
        : failed("unavailable", "Subscription was replaced or released.");
    }
    emit(initial);
    let processed = 0;
    while (ownsLease() && !lease.overflow && lease.early.length > 0) {
      if (processed === maxEarlyMessages) {
        lease.overflow = true;
        break;
      }
      processed += 1;
      forward(lease, lease.early.shift());
    }
    lease.initializing = false;
    if (lease.terminal) return lease.terminal;
    if (ownsLease() && lease.overflow) {
      const error = failed("failure", "Too many events before initialization completed.");
      retire(error, lease);
      return error;
    }
    return ownsLease()
      ? { ok: true, value: undefined }
      : failed("unavailable", "Subscription closed before initialization completed.");
  }

  const first = await reconnect();
  if (!first.ok) return first;
  return {
    ok: true,
    value: {
      reconnect,
      unsubscribe: () => {
        disposed = true;
        if (active) release(active);
      },
    },
  };
}
