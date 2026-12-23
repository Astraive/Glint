// What stopped Glint from doing what was asked, and what is still as it was
// (MGR-010). Pure. Every sentence rests on what the core or its doctor said;
// what nobody said is left out, so nothing here sounds better than it is.

import { platformName } from "./installed/words.ts";
import type { CoreSnapshot, Problem, SystemReport, ThemeList, ThemeReview } from "./ipc.ts";
import { plural } from "./status.ts";

/** The core's warning for a page that crashed or stopped answering (RND-004). */
export const RENDERER_CRASHED = "GLINT_CORE_WARN_RENDERER_CRASHED";

/** The core keeps this profile for safe mode. */
export const SAFE_MODE = "safe-mode";

/** A plate that explains one state. */
export interface StateView {
  title: string;
  /** What happened, what stays and what to do, one thing each. */
  facts: string[];
  code: string;
}

/**
 * A theme's page died: what the core did about it, in its own words, and what is
 * shown now. The core keeps the newest crash of each surface, and only while the
 * theme is shown. In safe mode it is the crash that led there or one of the default
 * theme, so nothing here says which.
 */
export function crashState({ warnings, theme }: Pick<CoreSnapshot, "warnings" | "theme">): StateView | null {
  const crashes = warnings.filter(({ code }) => code === RENDERER_CRASHED);
  if (crashes.length === 0) return null;
  const safe = theme?.profile_id === SAFE_MODE;
  return {
    title: safe ? "A theme crashed, and safe mode is on" : "A part of the theme crashed",
    facts: [
      ...crashes.map(({ message }) => `${message.charAt(0).toUpperCase()}${message.slice(1)}.`),
      ...(safe
        ? [
            `Glint shows ${theme.theme_id} ${theme.version} now, which comes with Glint.`,
            "Your profile is unchanged. Choose it again on the Customize page, or use another theme.",
          ]
        : ["The rest of the theme stays."]),
    ],
    code: RENDERER_CRASHED,
  };
}

/** Failures of a package itself, whatever its source. */
const INVALID = new Set(["invalid-archive", "invalid-manifest", "hash-mismatch"]);

export function isInvalidPackage({ failure }: Problem): boolean {
  return failure !== undefined && INVALID.has(failure);
}

/** After an invalid package: the theme in use, and what is left of the file. */
export function invalidPackageFacts(list: ThemeList | null, system: SystemReport | null): string[] {
  const active = list?.packages.find(({ digest }) => digest === list.active?.digest);
  const left = system?.report.installer?.stagingEntries ?? null;
  return [
    ...(active ? [`${active.id} ${active.version} is still in use.`] : []),
    ...(left === null
      ? []
      : [left === 0 ? "Nothing of the file was kept." : `${plural(left, "leftover")} of an installation will be removed when Glint starts again.`]),
  ];
}

/** Why an installed theme cannot be used here, naming what is missing; null when it can. */
export function incompatibility(review: ThemeReview): string | null {
  const reasons = new Map(review.permissions.map(({ id, reason }) => [id, reason]));
  const missing = (review.capability_notices ?? []).filter(({ status }) => status === "blocking").map(({ id }) => `${id}${reasons.has(id) ? ` (${reasons.get(id)?.replace(/\.$/, "")})` : ""}`);
  if (missing.length > 0) {
    return `It cannot be used on this system. It needs ${missing.join(" and ")}, which ${platformName(review.host)} does not offer Glint here. The theme in use stays.`;
  }
  return null;
}

/** Why nothing can be changed from this window; null when that is not the reason. */
export function refusal(problem: Problem | null): string | null {
  if (problem?.category !== "permission-denied" || !problem.code.startsWith("GLINT_IPC_")) return null;
  return "Changes are off here: the core belongs to another user or session, and it refused this window. Open Glint as the user who started it.";
}
