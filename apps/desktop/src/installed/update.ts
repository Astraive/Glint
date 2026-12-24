// The words of an update and of the way back (MGR-006). Pure. Everything here is
// what the core compared; nothing is guessed from version numbers.

import { surfaceName } from "../integrations/words.ts";
import type { PermissionInfo, SurfaceChange, ThemeReview, ThemeUpdate, UpdateLook } from "../ipc.ts";
import { permissionViews, platformName } from "./words.ts";

/** What came of asking a source that has no newer version. */
export function nothingNewer(state: Exclude<UpdateLook["state"], "available">, name: string): string {
  switch (state) {
    case "no-source":
      return `${name} came from a file, so there is no place to look for a newer one. Choose a newer file to install it.`;
    case "current":
      return `The source of ${name} has nothing newer.`;
    case "changed":
      return `The source of ${name} has something else under the same version now, or another theme. Glint keeps what you installed.`;
  }
}

/** What a permission that needs a yes is: `state` says why it needs one. */
export interface AskedPermission extends PermissionInfo {
  state: "New" | "Required now" | "Allowed before";
}

/** The permissions that need a yes, with Glint's own words for each. */
export function askedPermissions({ added, restored, from, to }: ThemeUpdate): AskedPermission[] {
  const known = new Set(from.permissions.map(({ id }) => id));
  return to.permissions.flatMap((permission) => {
    if (restored.includes(permission.id)) return [{ ...permission, state: "Allowed before" as const }];
    if (!added.includes(permission.id)) return [];
    return [{ ...permission, state: known.has(permission.id) ? ("Required now" as const) : ("New" as const) }];
  });
}

/** What works differently on this system, or that nothing does. */
export function compatibilityChanges(from: ThemeReview, to: ThemeReview): string[] {
  const hosts = (review: ThemeReview) => new Map(permissionViews(review).map(({ id, host }) => [id, host]));
  const [before, after] = [hosts(from), hosts(to)];
  const names = (some: string[]) => some.map(platformName).join(", ");
  const added = to.platforms.filter((platform) => !from.platforms.includes(platform));
  const dropped = from.platforms.filter((platform) => !to.platforms.includes(platform));
  return [
    ...[...after].flatMap(([id, host]) => (host !== null && host !== before.get(id) ? [`${id}: ${host}`] : [])),
    ...[...before].flatMap(([id, host]) => (host !== null && after.get(id) === null ? [`${id}: works here now.`] : [])),
    ...(added.length > 0 ? [`New: it is also made for ${names(added)}.`] : []),
    ...(dropped.length > 0 ? [`Not made for ${names(dropped)} any more.`] : []),
  ];
}

/** Where one surface comes from after the change, and why. */
export function surfaceText(change: SurfaceChange): string {
  const { before, after, effect, moved, blocked } = change;
  const what: Record<string, string> = {
    unchanged: `stays from ${after}`,
    updated: `${before} becomes ${after}`,
    replaced: `falls back to ${after}, because the other version does not have it`,
    added: `new, from ${after}`,
    removed: "goes away, because the other version does not have it",
  };
  return [
    `${surfaceName(change.surface)}: ${what[effect] ?? `${before ?? "nothing"} becomes ${after ?? "nothing"}`}`,
    ...(moved ? ["in another place or size"] : []),
    ...(blocked ? [`not shown on this system, which lacks ${blocked}`] : []),
  ].join(", ");
}

/** What came of it. */
export function updatedText({ from, to, profiles }: ThemeUpdate, back: boolean): string {
  const used = profiles.length === 0 ? "No profile uses it." : `Used by ${profiles.map(({ id }) => id).join(", ")}.`;
  return back
    ? `${to.id} is ${to.version} again. ${used} ${from.version} stays installed.`
    : `${to.id} is ${to.version} now. ${used} ${from.version} stays installed, and “Go back” returns to it.`;
}
