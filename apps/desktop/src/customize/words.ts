// The words of the profile editor (MGR-007). Pure. Where a value comes from is
// what the resolver said; what would take over is worked out from which themes
// have the surface, in the resolver's own order.

import type { SurfacePlacement } from "@glint/types/surfaces";
import { stateOf, surfaceName } from "../integrations/words.ts";
import { platformName } from "../installed/words.ts";
import type { Finding, PlannedSurface, ProfileInspection, ProfileTheme } from "../ipc.ts";
import type { Tone } from "../status.ts";
import { sizesOf } from "./layout.ts";

const LAYERS: Record<string, string> = {
  default: "The theme that comes with Glint",
  "base-theme": "The profile's theme",
  "surface-override": "Your choice for this surface",
  user: "Your change",
  monitor: "Your change for one monitor",
  "host-restriction": "This system's limits",
};

export function layerText(layer: string): string {
  return LAYERS[layer] ?? layer;
}

/** `id@version` as people write it. */
export function releaseText(label: string): string {
  return label.replace(/@([^@]*)$/, " $1");
}

export interface Step {
  title: string;
  theme: string;
  /** It has the surface. */
  has: boolean;
  wins: boolean;
}

const DEFAULT_ID = "official.default";

/** The themes that are asked for a surface, the first one first. */
export function stepsOf(surface: string, { plan, offered = {}, profile }: ProfileInspection): Step[] {
  const label = ({ id, version }: ProfileTheme) => `${id}@${version}`;
  const planned = plan.surfaces[surface];
  const step = (layer: string, theme: string): Step => ({
    title: layerText(layer),
    theme: releaseText(theme),
    has: offered[theme]?.includes(surface) ?? false,
    wins: planned?.layer === layer,
  });
  const chosen = profile.surfaces[surface];
  const base = profile.base_theme;
  const bundled = Object.keys(offered).find((theme) => theme.startsWith(`${DEFAULT_ID}@`) && theme !== (base && label(base)));
  return [
    ...(chosen ? [step("surface-override", label(chosen))] : []),
    ...(base ? [step("base-theme", label(base))] : []),
    // The default theme's own widgets are only there while it is in use.
    ...(bundled && !(base && surface.startsWith("custom:")) ? [step("default", bundled)] : []),
  ];
}

/** What takes over when the theme of a surface cannot be used, or that nothing does. */
export function fallbackText(surface: string, inspection: ProfileInspection): string {
  const planned = inspection.plan.surfaces[surface];
  if (planned?.fallback) {
    const { theme, reason, to } = planned.fallback;
    return `${releaseText(theme)} cannot supply it (${reasonText(reason)}), so ${layerText(to).toLowerCase()} does.`;
  }
  const steps = stepsOf(surface, inspection);
  const next = steps.slice(steps.findIndex(({ wins }) => wins) + 1).find(({ has }) => has);
  return next ? `If that theme cannot be used, ${next.theme} takes over.` : "No fallback: if that theme cannot be used, this surface is not shown.";
}

const REASONS: Record<string, string> = {
  missing: "it is not installed",
  corrupt: "its files are damaged",
  mismatch: "another release is in its place",
  "not-provided": "it does not have this surface",
  invalid: "its surface has a mistake",
  unlocked: "it is not locked yet",
  "lock-version-mismatch": "the profile is locked to another version",
  "digest-mismatch": "its content changed",
  "origin-mismatch": "it comes from elsewhere now",
  "capability-refused": "it needs something this system does not offer",
};

function reasonText(reason: string): string {
  return REASONS[reason] ?? reason;
}

/** Whether a surface is shown on this system. */
export function shownText(surface: string, { plan, resolution = [] }: ProfileInspection, host: string): { tone: Tone; text: string } {
  const planned = plan.surfaces[surface];
  if (planned === undefined) return { tone: "down", text: "Not shown. No theme supplies it." };
  if (planned.status.state === "blocked") return { tone: "down", text: `Not shown. ${host === "" ? "This system" : platformName(host)} does not offer Glint ${planned.status.capability}.` };
  const capability = resolution.find((entry) => entry.surface === surface)?.capability;
  const state = capability === undefined ? null : stateOf(capability);
  if (state !== null && state.tone === "down") return { tone: "down", text: `Not shown. ${state.text}.` };
  return { tone: planned.fallback ? "attention" : "ok", text: planned.fallback ? "Shown, from a fallback" : "Shown" };
}

const PLACES: Record<string, string> = {
  "top-left": "top left",
  "top-right": "top right",
  "bottom-left": "bottom left",
  "bottom-right": "bottom right",
  center: "centre",
};

export const KINDS: Record<SurfacePlacement["kind"], string> = {
  edge: "Along an edge",
  floating: "Among the windows",
  desktop: "Behind the windows",
  overlay: "Above the windows",
  popup: "Pops up",
};

export function placeName(anchor: string): string {
  return PLACES[anchor] ?? anchor;
}

/** A place in one sentence, for the list and for who cannot see the drawing. */
export function placementText(placement: SurfacePlacement): string {
  const { kind, anchor, margin, width, height } = placement;
  if (kind === "desktop") return "Fills the monitor behind the windows";
  const has = sizesOf(placement);
  const size = [has.width && width ? `${width} wide` : "", has.height && height ? `${height} high` : ""].filter(Boolean).join(", ");
  return [
    `${KINDS[kind]}, ${placeName(anchor ?? "center")}`,
    size || "as large as its content",
    ...(anchor === "center" ? [] : [margin === 0 ? "at the edge" : `${margin} from the edge`]),
  ].join(", ");
}

const FINDINGS: Record<string, string> = {
  GLINT_RESOLVE_THEME_UNAVAILABLE: "This theme cannot be used; what is below it takes over.",
  GLINT_RESOLVE_THEME_MISMATCH: "Another release is installed under this name.",
  GLINT_RESOLVE_SURFACE_NOT_PROVIDED: "The theme you chose does not have this surface.",
  GLINT_RESOLVE_SURFACE_INVALID: "The theme's surface has a mistake.",
  GLINT_RESOLVE_SURFACE_UNRESOLVED: "No theme supplies this surface.",
  GLINT_RESOLVE_TOKENS_UNAVAILABLE: "No theme supplies colours and sizes.",
  GLINT_RESOLVE_SURFACE_BLOCKED: "This system does not offer what it needs.",
  GLINT_RESOLVE_TOKEN_UNKNOWN: "Glint has no value with this name.",
  GLINT_RESOLVE_TOKEN_BRAND_NAME: "This name belongs to a brand, not to a role.",
  GLINT_RESOLVE_TOKEN_INVALID_VALUE: "That is no valid value here, so the theme's own stays.",
  GLINT_RESOLVE_TOKEN_LOW_CONTRAST: "Text would be too hard to read with it, so the theme's own stays.",
  GLINT_RESOLVE_LAYOUT_SURFACE_UNKNOWN: "The profile places a surface that it does not have.",
  GLINT_RESOLVE_LAYOUT_INVALID: "This place does not work for the surface, so the theme's own stays.",
  GLINT_RESOLVE_MONITOR_SURFACE_UNKNOWN: "The profile places a surface that it does not have on a monitor.",
  GLINT_RESOLVE_MONITOR_OVERRIDE_INVALID: "This place does not work on that monitor, so the one for every monitor stays.",
  GLINT_RESOLVE_WORKSPACE_SURFACE_UNKNOWN: "The profile places a surface that it does not have on a workspace.",
  GLINT_RESOLVE_WORKSPACE_OVERRIDE_INVALID: "This place does not work on that workspace, so the usual one stays.",
  GLINT_RESOLVE_WORKSPACES_UNAVAILABLE: "Glint cannot tell workspaces apart on this system, so they are all alike.",
  GLINT_RESOLVE_WALLPAPER_ASSET_MISSING: "The theme does not have the wallpaper you chose.",
  GLINT_RESOLVE_FALLBACK_TO_BASE: "The profile's theme supplies it instead.",
  GLINT_RESOLVE_FALLBACK_TO_DEFAULT: "The theme that comes with Glint supplies it instead.",
  GLINT_RESOLVE_SCHEME_UNAVAILABLE: "The theme does not have the system's colour scheme.",
  GLINT_RESOLVE_OVERRIDE_RESTRICTED: "This system's settings win over your change.",
};

export function findingText({ code }: Finding): string {
  return FINDINGS[code] ?? code;
}

/** What the resolver says about one place of the document. */
export function findingsAt(findings: readonly Finding[], pointer: string): Finding[] {
  return findings.filter((finding) => finding.pointer === pointer || finding.pointer.startsWith(`${pointer}/`));
}

/** Everything that saving would change, one thing each. */
export function changesOf(before: ProfileInspection, after: ProfileInspection): string[] {
  const changes: string[] = [];
  const theme = ({ theme: { id, version } }: PlannedSurface) => `${id} ${version}`;
  const surfaces = new Set([...Object.keys(before.plan.surfaces), ...Object.keys(after.plan.surfaces)]);
  for (const id of [...surfaces].sort()) {
    const [was, now] = [before.plan.surfaces[id], after.plan.surfaces[id]];
    const name = surfaceName(id);
    if (was === undefined && now !== undefined) changes.push(`${name} is added, from ${theme(now)}.`);
    if (was !== undefined && now === undefined) changes.push(`${name} goes away.`);
    if (was === undefined || now === undefined) continue;
    if (theme(was) !== theme(now)) changes.push(`${name} comes from ${theme(now)} instead of ${theme(was)}.`);
    if (placementText(was.placement) !== placementText(now.placement)) changes.push(`${name}: ${lower(placementText(now.placement))}. Before: ${lower(placementText(was.placement))}.`);
    if (was.placement.monitor !== now.placement.monitor) changes.push(`${name} is on ${TARGETS[now.placement.monitor].toLowerCase()}.`);
    for (const key of new Set([...Object.keys(was.monitors), ...Object.keys(now.monitors)])) {
      const text = (surface: PlannedSurface) => {
        const own = surface.monitors[key];
        return own === undefined ? "as on every monitor" : own.visible ? lower(placementText(own.placement)) : "not shown";
      };
      if (text(was) !== text(now)) changes.push(`${name} on ${monitorName(key)}: ${text(now)}.`);
    }
  }
  for (const [name, now] of Object.entries(after.plan.tokens)) {
    const was = before.plan.tokens[name];
    if (was?.value !== now.value) changes.push(`${name} is ${now.value} instead of ${was?.value ?? "nothing"}.`);
  }
  const pinned = (inspection: ProfileInspection) => new Set(inspection.profile.locked.map(({ id, version }) => `${id} ${version}`));
  const [had, has] = [pinned(before), pinned(after)];
  for (const release of has) if (!had.has(release)) changes.push(`The profile is locked to exactly ${release}.`);
  for (const release of had) if (!has.has(release)) changes.push(`The profile does not need ${release} any more.`);
  return changes;
}

const lower = (text: string) => text.charAt(0).toLowerCase() + text.slice(1);

export const TARGETS: Record<SurfacePlacement["monitor"], string> = {
  primary: "Main monitor",
  active: "Monitor in use",
  all: "Every monitor",
};

export function monitorName(key: string): string {
  return key === "primary" ? "the main monitor" : key === "secondary" ? "the second monitor" : `the monitor ${key}`;
}

/** Tokens by their first word, as the theme format groups them. */
export function tokenGroups(names: readonly string[]): [string, string[]][] {
  const groups = new Map<string, string[]>();
  for (const name of names) {
    const group = name.slice(0, name.indexOf("."));
    groups.set(group, [...(groups.get(group) ?? []), name]);
  }
  return [...groups];
}

const GROUPS: Record<string, string> = {
  accent: "Accent",
  background: "Backgrounds",
  border: "Borders",
  elevation: "Shadows",
  focus: "Focus ring",
  font: "Text",
  motion: "Motion",
  radius: "Corners",
  panel: "Panel",
  space: "Spacing",
  status: "Status colours",
  surface: "Surfaces",
  text: "Text colours",
};

export function groupName(group: string): string {
  return GROUPS[group] ?? group.charAt(0).toUpperCase() + group.slice(1);
}
