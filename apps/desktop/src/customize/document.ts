// Changes to a `profile.json` (MGR-007, MGR-008). Pure: every one returns a new
// document and leaves out what would be empty, so that a change taken back is
// the document from before. What the page does not know stays as it is.

import type { MonitorTarget, SurfacePlacement } from "@glint/types/surfaces";
import type { ProfileTheme } from "../ipc.ts";
import { placementKeys } from "./layout.ts";

type Keys = Record<string, unknown>;

export interface ProfileDocument extends Keys {
  schemaVersion: number;
  id: string;
  name: string;
  baseTheme?: ProfileTheme;
  surfaces?: Record<string, { theme: string; version: string }>;
  layout?: Record<string, Keys>;
  monitors?: Record<string, Record<string, Keys>>;
  tokenOverrides?: Record<string, string | number>;
}

/** `EVERYWHERE`, or the key of one monitor. */
export type Scope = string;
export const EVERYWHERE = "*";

/** `from` with `value` at `path`; `undefined` takes it out, with every object that is empty then. */
function put(from: Keys, path: readonly string[], value: unknown): Keys {
  const [key, ...rest] = path;
  if (key === undefined) return from;
  const { [key]: old, ...others } = from;
  const next = rest.length === 0 ? value : put((old as Keys | undefined) ?? {}, rest, value);
  const gone = next === undefined || (rest.length > 0 && Object.keys(next as Keys).length === 0);
  if (gone) return others;
  return key in from ? { ...from, [key]: next } : { ...others, [key]: next };
}

const change = (document: ProfileDocument, path: readonly string[], value: unknown) => put(document, path, value) as ProfileDocument;

export function withBase(document: ProfileDocument, theme: ProfileTheme | null): ProfileDocument {
  return change(document, ["baseTheme"], theme === null ? undefined : { id: theme.id, version: theme.version });
}

export function withSurface(document: ProfileDocument, surface: string, theme: ProfileTheme | null): ProfileDocument {
  return change(document, ["surfaces", surface], theme === null ? undefined : { theme: theme.id, version: theme.version });
}

export function withToken(document: ProfileDocument, name: string, value: string | null): ProfileDocument {
  return change(document, ["tokenOverrides", name], value === null ? undefined : value);
}

const pathOf = (scope: Scope, surface: string) => (scope === EVERYWHERE ? ["layout", surface] : ["monitors", scope, surface]);

function keysOf(document: ProfileDocument, scope: Scope, surface: string): Keys {
  return (scope === EVERYWHERE ? document.layout?.[surface] : document.monitors?.[scope]?.[surface]) ?? {};
}

/** Whether the user placed the surface there. */
export function isPlaced(document: ProfileDocument, scope: Scope, surface: string): boolean {
  return Object.keys(keysOf(document, scope, surface)).some((key) => key !== "visible");
}

export function withPlacement(document: ProfileDocument, scope: Scope, surface: string, placement: SurfacePlacement): ProfileDocument {
  const { visible, monitor } = keysOf(document, scope, surface);
  return change(document, pathOf(scope, surface), {
    ...placementKeys(placement),
    ...(monitor === undefined ? {} : { monitor }),
    ...(visible === undefined ? {} : { visible }),
  });
}

/** Which monitors a surface is on; the theme's own choice without a target. */
export function withTarget(document: ProfileDocument, surface: string, target: MonitorTarget): ProfileDocument {
  return change(document, ["layout", surface, "monitor"], target);
}

/** The place the theme gives it, or the one for every monitor. */
export function withoutPlacement(document: ProfileDocument, scope: Scope, surface: string): ProfileDocument {
  return change(document, pathOf(scope, surface), undefined);
}

export function withVisible(document: ProfileDocument, scope: Scope, surface: string, visible: boolean): ProfileDocument {
  if (scope === EVERYWHERE) return document;
  return change(document, [...pathOf(scope, surface), "visible"], visible ? undefined : false);
}

export function sameDocument(a: ProfileDocument, b: ProfileDocument): boolean {
  return canonical(a) === canonical(b);
}

function canonical(value: unknown): string {
  if (typeof value !== "object" || value === null) return JSON.stringify(value) ?? "";
  if (Array.isArray(value)) return `[${value.map(canonical).join()}]`;
  const entries = Object.entries(value as Keys).sort(([a], [b]) => (a < b ? -1 : 1));
  return `{${entries.map(([key, entry]) => `${JSON.stringify(key)}:${canonical(entry)}`).join()}}`;
}
