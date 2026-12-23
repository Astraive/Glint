// The words of the Integrations page (MGR-009). Pure, so that what is not
// offered, not granted or not known is never worded as if it were.

import { CAPABILITY_IDS, CAPABILITY_REGISTRY, type CapabilityId } from "@glint/types/capabilities";
import type { CapabilitySummary, CoreSnapshot, DoctorReport, SurfaceResolution, ThemeSummary } from "../ipc.ts";
import type { StatusRow, Tone } from "../status.ts";

const STATES: Record<string, { tone: Tone; text: string }> = {
  supported: { tone: "ok", text: "Works here" },
  "read-only": { tone: "attention", text: "Can be read, not changed" },
  experimental: { tone: "attention", text: "Works, experimental" },
  "permission-required": { tone: "attention", text: "Needs a permission from the system first" },
  "unsupported-platform": { tone: "down", text: "This system has no such thing" },
  "unsupported-session": { tone: "down", text: "This desktop session does not offer it" },
  "hardware-unavailable": { tone: "down", text: "The device is not there" },
  "temporary-unavailable": { tone: "down", text: "Not available just now" },
  conflict: { tone: "down", text: "Something else is using it" },
  "unknown-capability": { tone: "down", text: "Not offered here" },
};

/** What a capability state means. A state this version does not know is shown as it is. */
export function stateOf(state: string): { tone: Tone; text: string } {
  return STATES[state] ?? { tone: "down", text: `Not usable (${state})` };
}

function specOf(id: string) {
  return Object.hasOwn(CAPABILITY_REGISTRY, id) ? CAPABILITY_REGISTRY[id as CapabilityId] : undefined;
}

export interface Feature {
  id: string;
  summary: string;
  tone: Tone;
  state: string;
  /** Using it changes a setting of the system itself. */
  changesSystem: boolean;
}

/** Every feature Glint knows: what the system offers, and the rest. */
export function features(capabilities: CapabilitySummary): { offered: Feature[]; missing: Feature[] } {
  const states = new Map(capabilities.states?.map(({ id, state }) => [id, state]));
  const all = CAPABILITY_IDS.map((id) => {
    const { tone, text } = stateOf(states.get(id) ?? "unknown-capability");
    const { summary, effect } = CAPABILITY_REGISTRY[id];
    return { id, summary, tone, state: text, changesSystem: effect === "os-managed-setting" };
  });
  return { offered: all.filter(({ id }) => states.has(id)), missing: all.filter(({ id }) => !states.has(id)) };
}

/** `control-center` as people write it, and `custom:dev.example.clock` as a clock. */
export function surfaceName(id: string): string {
  const name = id.replace(/^custom:.*\./, "").replaceAll("-", " ").replace(/\bosd\b/, "OSD");
  return name.charAt(0).toUpperCase() + name.slice(1);
}

export interface SurfaceView {
  id: string;
  name: string;
  tone: Tone;
  text: string;
}

/** What each surface of the theme in use does on this system, and why. */
export function surfaceViews(theme: ThemeSummary): SurfaceView[] {
  const shown = new Set(theme.surfaces);
  const resolved = new Map(theme.resolution?.map((surface) => [surface.surface, surface]));
  return [...new Set([...theme.surfaces, ...theme.skipped, ...resolved.keys()])].sort().map((id) => {
    const resolution = resolved.get(id);
    const name = surfaceName(id);
    if (shown.has(id)) return { id, name, tone: "ok", text: `Supported${sourceText(resolution)}` };
    const why = resolution ? stateOf(resolution.capability) : null;
    return { id, name, tone: "down", text: why && why.tone !== "ok" ? `Not shown. ${why.text}.` : "Not shown." };
  });
}

function sourceText(resolution: SurfaceResolution | undefined): string {
  if (!resolution?.fallback) return "";
  return `, in place of ${resolution.fallback.from} (${resolution.fallback.reason})`;
}

export interface PermissionRow {
  id: string;
  summary: string;
  granted: boolean;
  /** The surfaces that ask for it. */
  surfaces: string[];
}

/** The permissions the theme in use asks for, each once. */
export function permissionRows(theme: ThemeSummary): PermissionRow[] {
  const rows = new Map<string, PermissionRow>();
  for (const { surface, permissions } of theme.resolution ?? []) {
    for (const { id, granted } of permissions) {
      const row: PermissionRow = rows.get(id) ?? { id, summary: specOf(id)?.summary ?? id, granted, surfaces: [] };
      // Granted only when it is for every surface that asks.
      row.granted &&= granted;
      row.surfaces.push(surfaceName(surface));
      rows.set(id, row);
    }
  }
  return [...rows.values()].sort((a, b) => a.id.localeCompare(b.id));
}

/** The adapter Glint has when there is none for the system. */
const NO_ADAPTER = "headless";

export function adapterText(capabilities: CapabilitySummary): { headline: string; lead: string } {
  const { adapter, advertised, usable, discovery_error } = capabilities;
  if (discovery_error !== null) {
    return {
      headline: "Features unknown",
      lead: `The adapter ${adapter} could not find out what this system offers (${discovery_error}). Until it can, nothing is used.`,
    };
  }
  if (adapter === NO_ADAPTER) {
    return {
      headline: "No system features yet",
      lead: "This version of Glint has no adapter for your system. It draws nothing on your desktop and changes none of its settings.",
    };
  }
  return {
    headline: `${usable} of ${advertised} usable`,
    lead: `The adapter ${adapter} asked this system what it offers. Themes can only use what works here.`,
  };
}

/** What `glint doctor` says about one thing, word for word. */
export function checkText(report: DoctorReport, id: string): string | null {
  return report.checks.find((check) => check.id === id)?.message ?? null;
}

export function adapterRows(snapshot: CoreSnapshot, report: DoctorReport | null): StatusRow[] {
  const { capabilities } = snapshot;
  if (capabilities === null) return [];
  const check = report && checkText(report, "capabilities");
  return [
    { label: "Adapter", value: capabilities.adapter },
    { label: "Offered", value: String(capabilities.advertised) },
    { label: "Usable", value: String(capabilities.usable) },
    { label: "Times asked", value: String(capabilities.generation) },
    { label: "Error", value: capabilities.discovery_error ?? "none" },
    ...(check ? [{ label: "glint doctor", value: check }] : []),
  ];
}
