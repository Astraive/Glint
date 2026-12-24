// Runtime mirror of crates/glint-surfaces. Use its generated vocabulary,
// limits and catalog; keep the remaining checks in Rust's first-error order.
import {
  ANCHORS,
  CUSTOM_SURFACE_CAPABILITY,
  DISMISS_TRIGGERS,
  EDGE_ANCHORS,
  FOCUS_POLICIES,
  MONITOR_TARGETS,
  PLACEMENT_KINDS,
  STANDARD_SURFACE_KINDS,
  SURFACE_CATALOG,
  SURFACE_LIMITS,
  type CustomSurfaceId,
  type DismissTrigger,
  type PlacementKind,
  type SurfaceBehavior,
  type SurfaceCatalogEntry,
  type SurfaceDefinition,
  type SurfaceErrorCode,
  type SurfaceKind,
  type SurfacePlacement,
} from "@glint/types/surfaces";

import type { Diagnostic } from "./codes.ts";
import { asciiLower, byteLength, child, compareUtf8, isIdSegment, pathProblem } from "./json-helpers.ts";
import type { JsonObject, JsonValue } from "./strict-json.ts";

export type SurfaceError = Diagnostic<SurfaceErrorCode>;

export class SurfaceRejection extends Error {
  readonly diagnostic: SurfaceError;

  constructor(code: SurfaceErrorCode, pointer: string, message: string) {
    super(`${code} at ${pointer}: ${message}`);
    this.diagnostic = { code, pointer, message };
  }
}

function reject(code: SurfaceErrorCode, pointer: string, message: string): never {
  throw new SurfaceRejection(code, pointer, message);
}

function wrongType(pointer: string, expected: string, value: JsonValue): never {
  return reject("GLINT_SURFACE_INVALID_TYPE", pointer, `expected ${expected}, found ${value.type}`);
}

const DEFINITION_FIELDS = ["entry", "placement", "behavior"];
const SIZE_FIELDS = ["width", "height", "minWidth", "maxWidth", "minHeight", "maxHeight"] as const;
const PLACEMENT_FIELDS = ["kind", "anchor", "monitor", ...SIZE_FIELDS, "margin"];
const BEHAVIOR_FIELDS = ["focus", "reserveWorkArea", "dismissOn", "autoHideMs", "clickThrough"];
const CUSTOM_PREFIX = "custom:";
const I64_MIN = -(1n << 63n);

// Obj::optional_int distinguishes an I64 (range error) from an F64 (type
// error). For negatives, only a nonzero integer lexeme within i64 counts;
// positive u64 values are already classified by the strict JSON reader.
function isNegativeI64(raw: string): boolean {
  return raw.length <= 20 && /^-[1-9][0-9]*$/.test(raw) && BigInt(raw) >= I64_MIN;
}

const EMPTY_OBJECT: ReadonlyMap<string, JsonValue> = new Map();

class SurfaceObject {
  readonly pointer: string;
  readonly entries: ReadonlyMap<string, JsonValue>;

  constructor(node: JsonValue | undefined, pointer: string, fields: readonly string[]) {
    this.pointer = pointer;
    if (node !== undefined && node.type !== "object") wrongType(pointer, "an object", node);
    this.entries = node?.entries ?? EMPTY_OBJECT;
    const unknown = [...this.entries.keys()].sort(compareUtf8).find((key) => !fields.includes(key));
    if (unknown !== undefined) {
      reject(
        "GLINT_SURFACE_UNKNOWN_FIELD",
        this.child(unknown),
        `${JSON.stringify(unknown)} is not a known field here; expected one of: ${fields.join(", ")}`,
      );
    }
  }

  child(key: string): string {
    return child(this.pointer, key);
  }

  missing(key: string, message: string): never {
    return reject("GLINT_SURFACE_MISSING_FIELD", this.child(key), message);
  }

  conflict(key: string, message: string): never {
    return reject("GLINT_SURFACE_CONFLICT", this.child(key), message);
  }

  word<T extends string>(key: string, words: readonly T[]): T | undefined {
    const value = this.entries.get(key);
    return value === undefined ? undefined : vocabulary(this.child(key), value, words);
  }

  flag(key: string): boolean {
    const value = this.entries.get(key);
    if (value === undefined) return false;
    if (value.type !== "boolean") wrongType(this.child(key), "a boolean", value);
    return value.value;
  }

  int(key: string, min: number, max: number): number | undefined {
    const value = this.entries.get(key);
    if (value === undefined) return undefined;
    const pointer = this.child(key);
    if (value.type !== "number" || (value.u64 === null && !isNegativeI64(value.raw))) {
      wrongType(pointer, "an integer", value);
    }
    if (value.u64 === null || value.u64 < BigInt(min) || value.u64 > BigInt(max)) {
      reject("GLINT_SURFACE_OUT_OF_RANGE", pointer, `${value.raw} is outside ${min}..=${max}`);
    }
    return Number(value.u64);
  }
}

function includes<T extends string>(words: readonly T[], text: string): text is T {
  return (words as readonly string[]).includes(text);
}

function vocabulary<T extends string>(pointer: string, value: JsonValue, words: readonly T[]): T {
  if (value.type !== "string") wrongType(pointer, "a string", value);
  if (includes(words, value.value)) return value.value;
  return reject(
    "GLINT_SURFACE_INVALID_VALUE",
    pointer,
    `${JSON.stringify(value.value)} is not one of: ${words.join(", ")}`,
  );
}

function parseKind(id: string, pointer: string): SurfaceKind {
  if (id.startsWith(CUSTOM_PREFIX)) {
    const segments = id.slice(CUSTOM_PREFIX.length).split(".");
    if (
      byteLength(id) <= SURFACE_LIMITS.maxSurfaceIdLength &&
      segments.length >= 2 &&
      segments.every(isIdSegment)
    ) {
      return id as CustomSurfaceId;
    }
    return reject(
      "GLINT_SURFACE_INVALID_CUSTOM_ID",
      pointer,
      "custom surfaces need at least two dot-separated lowercase segments after custom:",
    );
  }
  if (includes(STANDARD_SURFACE_KINDS, id)) return id;
  if (id.length <= 64 && /^[a-z]/.test(id) && isIdSegment(id)) {
    return reject(
      "GLINT_SURFACE_UNKNOWN_KIND",
      pointer,
      `${JSON.stringify(id)} is not a standard surface; use a known kind or custom:<namespace>.<name>`,
    );
  }
  return reject(
    "GLINT_SURFACE_INVALID_ID",
    pointer,
    "use a lowercase standard name or custom:<namespace>.<name>",
  );
}

function parseEntry(object: SurfaceObject): string {
  const value = object.entries.get("entry") ?? object.missing("entry", "a surface needs an entry document");
  const pointer = object.child("entry");
  if (value.type !== "string") wrongType(pointer, "a string", value);
  const path = value.value;
  const lower = asciiLower(path);
  const problem =
    pathProblem(path, SURFACE_LIMITS.maxEntrypointLength) ??
    (lower.endsWith(".html") || lower.endsWith(".htm")
      ? null
      : "entrypoints must be .html or .htm documents");
  if (problem !== null) {
    reject(
      "GLINT_SURFACE_INVALID_ENTRYPOINT",
      pointer,
      `${JSON.stringify(path)} is not a package-local HTML entrypoint: ${problem}`,
    );
  }
  return path;
}

function parsePlacement(
  definition: SurfaceObject,
  catalog: SurfaceCatalogEntry | undefined,
): SurfacePlacement {
  const obj = new SurfaceObject(
    definition.entries.get("placement"),
    definition.child("placement"),
    PLACEMENT_FIELDS,
  );
  const defaultKind = catalog?.placements[0];
  const kind =
    obj.word("kind", PLACEMENT_KINDS) ??
    defaultKind ??
    obj.missing("kind", "custom surfaces must declare placement.kind");
  if (catalog !== undefined && !catalog.placements.includes(kind)) {
    reject(
      "GLINT_SURFACE_UNSUPPORTED_PLACEMENT",
      obj.child("kind"),
      `${kind} placement is not supported here; allowed: ${catalog.placements.join(", ")}`,
    );
  }
  const anchor = obj.word("anchor", ANCHORS);
  const monitor = obj.word("monitor", MONITOR_TARGETS) ?? "primary";
  const sizes: Partial<Pick<SurfacePlacement, (typeof SIZE_FIELDS)[number]>> = {};
  for (const key of SIZE_FIELDS) {
    const value = obj.int(key, 1, SURFACE_LIMITS.maxLogicalPx);
    if (value !== undefined) sizes[key] = value;
  }
  const margin = obj.int("margin", 0, SURFACE_LIMITS.maxMarginPx) ?? 0;
  const out: SurfacePlacement = { kind, monitor, ...sizes, margin };
  const defaultAnchor = kind === defaultKind ? catalog?.defaultAnchor : undefined;

  if (kind === "desktop") {
    for (const key of ["anchor", ...SIZE_FIELDS, "margin"]) {
      if (obj.entries.has(key)) obj.conflict(key, `desktop placement fills the monitor; remove ${key}`);
    }
  } else if (kind === "edge") {
    const edge = anchor ?? defaultAnchor ?? obj.missing("anchor", "edge placement needs a cardinal anchor");
    if (!includes(EDGE_ANCHORS, edge)) {
      reject(
        "GLINT_SURFACE_INVALID_VALUE",
        obj.child("anchor"),
        "edge placement anchors to top, bottom, left or right",
      );
    }
    const horizontal = edge === "top" || edge === "bottom";
    const thickness = horizontal ? "height" : "width";
    const along = horizontal ? "width" : "height";
    for (const key of [along, "minWidth", "maxWidth", "minHeight", "maxHeight"]) {
      if (obj.entries.has(key)) obj.conflict(key, `edge surfaces span the edge; remove ${key}`);
    }
    out[thickness] ??=
      catalog?.defaultThickness ??
      obj.missing(thickness, `edge surfaces need their thickness as ${thickness}`);
    out.anchor = edge;
  } else {
    out.anchor = anchor ?? defaultAnchor ?? "center";
    checkAxis(obj, "width", "minWidth", "maxWidth", out);
    checkAxis(obj, "height", "minHeight", "maxHeight", out);
    if (kind === "popup" && monitor === "all") {
      obj.conflict("monitor", "a popup is one transient window; use primary or active");
    }
  }
  return out;
}

function checkAxis(
  obj: SurfaceObject,
  axis: "width" | "height",
  minKey: "minWidth" | "minHeight",
  maxKey: "maxWidth" | "maxHeight",
  placement: SurfacePlacement,
): void {
  const min = placement[minKey];
  const max = placement[maxKey];
  const size = placement[axis];
  if (min !== undefined && max !== undefined && min > max) {
    obj.conflict(maxKey, `${maxKey} is below ${minKey}`);
  }
  if (size !== undefined && ((min !== undefined && size < min) || (max !== undefined && size > max))) {
    obj.conflict(axis, `${axis} is outside its min/max constraints`);
  }
}

function dismissTriggers(value: JsonValue, pointer: string): DismissTrigger[] {
  if (value.type !== "array") wrongType(pointer, "an array of strings", value);
  const seen: DismissTrigger[] = [];
  for (const [index, element] of value.items.entries()) {
    const item = child(pointer, String(index));
    const trigger = vocabulary(item, element, DISMISS_TRIGGERS);
    if (seen.includes(trigger)) {
      reject("GLINT_SURFACE_INVALID_VALUE", item, `${JSON.stringify(trigger)} is listed twice`);
    }
    seen.push(trigger);
  }
  return seen;
}

function parseBehavior(
  definition: SurfaceObject,
  kind: PlacementKind,
  catalog: SurfaceCatalogEntry | undefined,
): SurfaceBehavior {
  const obj = new SurfaceObject(
    definition.entries.get("behavior"),
    definition.child("behavior"),
    BEHAVIOR_FIELDS,
  );
  const transient = kind === "overlay" || kind === "popup";
  const persistent = kind === "edge" || kind === "desktop";

  const focus =
    obj.word("focus", FOCUS_POLICIES) ??
    catalog?.defaultFocus ??
    obj.missing("focus", "custom surfaces must declare behavior.focus");
  if (kind === "desktop" && focus === "exclusive") {
    obj.conflict("focus", "desktop surfaces cannot take exclusive focus");
  }
  const reserveWorkArea = obj.flag("reserveWorkArea");
  if (reserveWorkArea && kind !== "edge")
    obj.conflict("reserveWorkArea", "only edge placements reserve work area");

  const dismiss = obj.entries.get("dismissOn");
  if (persistent && dismiss !== undefined) obj.conflict("dismissOn", `${kind} surfaces cannot be dismissed`);
  const dismissOn =
    dismiss !== undefined
      ? dismissTriggers(dismiss, obj.child("dismissOn"))
      : persistent
        ? []
        : [...(catalog?.defaultDismiss ?? [])];

  const delay = obj.int("autoHideMs", SURFACE_LIMITS.minAutoHideMs, SURFACE_LIMITS.maxAutoHideMs);
  if (delay !== undefined && !transient)
    obj.conflict("autoHideMs", "only overlay and popup surfaces auto-hide");
  const autoHideMs = transient ? (delay ?? catalog?.defaultAutoHideMs ?? undefined) : undefined;

  const clickThrough = obj.flag("clickThrough");
  if (clickThrough && kind !== "desktop" && kind !== "overlay") {
    obj.conflict("clickThrough", "only desktop and overlay surfaces can be click-through");
  }
  if (clickThrough && focus !== "none")
    obj.conflict("clickThrough", "a click-through surface cannot take focus");
  return {
    focus,
    reserveWorkArea,
    dismissOn,
    ...(autoHideMs === undefined ? {} : { autoHideMs }),
    clickThrough,
  };
}

/** The size keys that a placement of this kind at this anchor cannot have (Rust `unusable_size_keys`). */
function unusableSizeKeys(kind: string | undefined, anchor: string | undefined): readonly string[] {
  if (kind === "desktop") return ["anchor", "margin", ...SIZE_FIELDS];
  if (kind !== "edge") return [];
  const along = anchor === "left" || anchor === "right" ? "height" : "width";
  return [along, "minWidth", "maxWidth", "minHeight", "maxHeight"];
}

/**
 * @internal The surface with a variant's placement keys laid over the theme's
 * own (Rust `SurfaceDefinition::refined`; a variant cannot change the kind).
 */
export function parseRefinedSurface(id: string, value: JsonValue, keys: JsonObject): SurfaceDefinition {
  if (value.type !== "object") return parseSurfaceDefinition(id, value);
  const own = value.entries.get("placement");
  const placement = new Map(own?.type === "object" ? own.entries : []);
  const word = (key: string): string | undefined => {
    const found = keys.entries.get(key) ?? placement.get(key);
    return found?.type === "string" ? found.value : undefined;
  };
  if (keys.entries.has("anchor")) {
    const catalog = includes(STANDARD_SURFACE_KINDS, id) ? SURFACE_CATALOG[id] : undefined;
    const kind = placement.has("kind") ? word("kind") : catalog?.placements[0];
    for (const key of unusableSizeKeys(kind, word("anchor"))) placement.delete(key);
  }
  for (const [key, node] of keys.entries) placement.set(key, node);
  const entries = new Map(value.entries).set("placement", { type: "object", entries: placement });
  return parseSurfaceDefinition(id, { type: "object", entries });
}

/** @internal Resolve one parsed surfaces.<id> object; the public API is manifest preflight. */
export function parseSurfaceDefinition(id: string, value: JsonValue): SurfaceDefinition {
  const pointer = child("/surfaces", id);
  const kind = parseKind(id, pointer);
  const catalog: SurfaceCatalogEntry | undefined = includes(STANDARD_SURFACE_KINDS, kind)
    ? SURFACE_CATALOG[kind]
    : undefined;
  const obj = new SurfaceObject(value, pointer, DEFINITION_FIELDS);
  const entrypoint = parseEntry(obj);
  const placement = parsePlacement(obj, catalog);
  const behavior = parseBehavior(obj, placement.kind, catalog);
  return {
    id,
    kind,
    entrypoint,
    placement,
    behavior,
    capabilities: {
      required: [catalog?.capability ?? CUSTOM_SURFACE_CAPABILITY],
      optional: [...(catalog?.optionalCapabilities ?? [])],
    },
  };
}
