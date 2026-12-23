import { CAPABILITY_IDS, type CapabilityId } from "@glint/types";
import { acknowledged, failed, isRecord } from "./protocol.ts";
import { openSubscription, type SubscriptionSpec } from "./subscription.ts";
import type {
  Bridge,
  BridgeOperation,
  Result,
  ThemeClient,
  ThemeRuntimeContext,
  ThemeSetting,
  ThemeTokens,
} from "./types.ts";

const capabilityIds = new Set<string>(CAPABILITY_IDS);

type Request = <T>(
  operation: BridgeOperation,
  decode: (value: unknown) => Result<T>,
) => Promise<Result<T>>;

function validKey(key: unknown): key is string {
  return (
    typeof key === "string" &&
    key.length >= 1 &&
    key.length <= 64 &&
    /^[A-Za-z]/.test(key) &&
    !/[^A-Za-z0-9_-]/.test(key)
  );
}

function setting(value: unknown): value is ThemeSetting {
  return (
    typeof value === "boolean" ||
    (typeof value === "number" && Number.isFinite(value)) ||
    (typeof value === "string" && value.length <= 1024)
  );
}

function integer(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value);
}

function decodeContext(value: unknown): Result<ThemeRuntimeContext> {
  if (!isRecord(value)) return failed("failure", "Malformed theme runtime context.");
  const { bounds, grants, locale, platform, reducedMotion, scale } = value;
  if (
    (platform !== "windows" &&
      platform !== "linux" &&
      platform !== "macos" &&
      platform !== "other") ||
    typeof scale !== "number" ||
    !Number.isFinite(scale) ||
    scale <= 0 ||
    !isRecord(bounds) ||
    typeof reducedMotion !== "boolean" ||
    typeof locale !== "string" ||
    locale.length === 0 ||
    locale.length > 64 ||
    !Array.isArray(grants) ||
    !grants.every((id): id is CapabilityId => capabilityIds.has(id))
  ) {
    return failed("failure", "Malformed theme runtime context.");
  }
  const { x, y, width, height } = bounds;
  if (
    !integer(x) ||
    !integer(y) ||
    !integer(width) ||
    width < 0 ||
    !integer(height) ||
    height < 0
  ) {
    return failed("failure", "Malformed theme runtime bounds.");
  }
  try {
    // Validate the host-provided locale; never infer one from this process.
    new Intl.Locale(locale);
  } catch {
    return failed("failure", "Malformed theme runtime locale.");
  }
  return {
    ok: true,
    value: Object.freeze({
      platform,
      scale,
      bounds: Object.freeze({ x, y, width, height }),
      reducedMotion,
      locale,
      grants: Object.freeze([...grants]),
    }),
  };
}

function decodeTokens(value: unknown): Result<ThemeTokens> {
  if (
    !isRecord(value) ||
    (value.scheme !== "dark" && value.scheme !== "light") ||
    !isRecord(value.values)
  ) {
    return failed("failure", "Malformed theme tokens.");
  }
  const values: Record<string, string> = {};
  for (const [name, token] of Object.entries(value.values)) {
    if (typeof token !== "string") return failed("failure", "Malformed theme token.");
    values[name] = token;
  }
  return {
    ok: true,
    value: Object.freeze({ scheme: value.scheme, values: Object.freeze(values) }),
  };
}

function decodeSetting(value: unknown): Result<ThemeSetting | null> {
  return value === null || setting(value)
    ? { ok: true, value }
    : failed("failure", "Malformed theme setting.");
}

function channelSpec(channel: string): SubscriptionSpec<ThemeSetting | null> {
  return {
    operation: { method: "theme.channel.subscribe", params: { channel } },
    open: () => ({
      initial: decodeSetting,
      next: (raw) =>
        raw.type === "value"
          ? decodeSetting(raw.value)
          : failed("failure", "Malformed channel message."),
    }),
  };
}

/** The host owns the pre-bound namespace. No request carries a namespace selector. */
export function createThemeClient(
  bridge: Bridge,
  request: Request,
  timeoutMs: number,
): ThemeClient {
  return {
    storage: {
      get: (key) =>
        validKey(key)
          ? request({ method: "theme.storage.get", params: { key } }, decodeSetting)
          : Promise.resolve(failed("unsupported", "Invalid theme storage key.")),
      set: (key, value) =>
        validKey(key) && setting(value)
          ? request({ method: "theme.storage.set", params: { key, value } }, acknowledged)
          : Promise.resolve(failed("unsupported", "Invalid theme storage key or setting.")),
    },
    context: {
      get: () => request({ method: "theme.context.get", params: {} }, decodeContext),
    },
    tokens: {
      get: () => request({ method: "theme.tokens.get", params: {} }, decodeTokens),
    },
    channels: {
      publish: (channel, value) =>
        validKey(channel) && setting(value)
          ? request({ method: "theme.channel.publish", params: { channel, value } }, acknowledged)
          : Promise.resolve(failed("unsupported", "Invalid channel name or value.")),
      subscribe: (channel, listener) =>
        validKey(channel)
          ? openSubscription(bridge, channelSpec(channel), listener, timeoutMs)
          : Promise.resolve(failed("unsupported", "Invalid channel name.")),
    },
  };
}
