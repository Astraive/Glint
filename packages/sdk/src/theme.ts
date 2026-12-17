import { failed, isRecord } from "./protocol.ts";
import type {
  BridgeOperation,
  Result,
  ThemeClient,
  ThemeRuntimeContext,
  ThemeSetting,
} from "./types.ts";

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
  const { bounds, locale, platform, reducedMotion, scale } = value;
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
    locale.length > 64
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
    }),
  };
}

/** The host owns the pre-bound namespace. No request carries a namespace selector. */
export function createThemeClient(request: Request): ThemeClient {
  return {
    storage: {
      get: (key) =>
        validKey(key)
          ? request({ method: "theme.storage.get", params: { key } }, (value) =>
              value === null || setting(value)
                ? { ok: true, value }
                : failed("failure", "Malformed theme storage value."),
            )
          : Promise.resolve(failed("unsupported", "Invalid theme storage key.")),
      set: (key, value) =>
        validKey(key) && setting(value)
          ? request<void>({ method: "theme.storage.set", params: { key, value } }, (reply) =>
              reply === null
                ? { ok: true, value: undefined }
                : failed("failure", "Malformed theme storage acknowledgement."),
            )
          : Promise.resolve(failed("unsupported", "Invalid theme storage key or setting.")),
    },
    context: {
      get: () => request({ method: "theme.context.get", params: {} }, decodeContext),
    },
  };
}
