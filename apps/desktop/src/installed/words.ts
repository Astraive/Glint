// The words of the Installed page and its dialogs. Pure, so the honest
// wording (unsigned, not verified, not granted) is unit tested.

import type { CapabilityNotice, InstalledTheme, PermissionInfo, Problem, ThemeReview } from "../ipc.ts";
import { claimed, claimedAddress } from "../claimed.ts";
import { failureText, type StatusRow } from "../status.ts";

const PLATFORMS: Record<string, string> = { windows: "Windows", linux: "Linux", macos: "macOS" };

export function platformName(id: string): string {
  return PLATFORMS[id] ?? id;
}

/** The last part of a path or address. */
function baseName(locator: string): string {
  return locator.split(/[\\/]/).filter(Boolean).at(-1) ?? locator;
}

/** A repository's address as people write it. */
export function addressText(url: string): string {
  return url.replace(/^https:\/\//, "").replace(/\.git$/, "");
}

type Source = Pick<InstalledTheme, "origin" | "source_kind" | "source_locator">;

/** Where a package came from, without the private part of a local path. */
export function originText({ origin, source_kind, source_locator }: Source): string {
  if (source_locator.startsWith("bundled:")) return "Comes with Glint";
  switch (source_kind) {
    case "local-archive":
      return `Local file ${baseName(source_locator)}`;
    case "local-directory":
      return `Local folder ${baseName(source_locator)}`;
    case "registry":
      return `Registry ${addressText(source_locator)}`;
    case "git":
      return `Git repository ${claimedAddress(source_locator)}`;
    case "artifact-url":
      return `Link ${claimedAddress(source_locator)}`;
    default:
      return claimedAddress(origin);
  }
}

/** Whether somebody put it on a server; a file of the user's is not from outside. */
export function isDownload({ source_kind }: Pick<InstalledTheme, "source_kind">): boolean {
  return source_kind === "registry" || source_kind === "git" || source_kind === "artifact-url";
}

/**
 * Who answers for a package from this source. `official`: the bridge says that it
 * is from the registry that comes with Glint. No name or ID can say that.
 */
export function sourceNote(source: Source, official: boolean): string {
  if (official) return "From Glint's own registry. Nobody has signed this package.";
  if (!isDownload(source)) return `From this computer: ${originText(source)}.`;
  return `External source: ${originText(source)}. Only its owner decides what is there. Glint checked that the package is well formed, not who made it.`;
}

export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

export function dateText(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

export type Use = "active" | "used" | "unused";

export function usageOf(theme: InstalledTheme, activeDigest: string | undefined): { use: Use; text: string } {
  if (theme.digest === activeDigest) return { use: "active", text: "In use" };
  if (theme.profiles?.length) return { use: "used", text: `Used by ${theme.profiles.join(", ")}` };
  return { use: "unused", text: "Not in use" };
}

/** Why a theme cannot be removed, or what removing it does to profiles. */
export type RemovalCase = { kind: "pinned" | "default" | "free" } | { kind: "used"; profiles: string[] };

export function removalOf(theme: InstalledTheme): RemovalCase {
  if (theme.pinned) return { kind: "pinned" };
  if (!theme.profiles?.length) return { kind: "free" };
  // The default theme is what the others fall back to.
  return theme.bundled ? { kind: "default" } : { kind: "used", profiles: theme.profiles };
}

/**
 * The signature row. Nothing here may sound like a check that did not
 * happen: Glint cannot verify a signature before SEC-005.
 */
export function signatureText(signing: string): string {
  return signing === "unsigned"
    ? "Unsigned. Nobody has checked who made this theme or whether it was changed."
    : `Not checked (${claimed(signing)}). Glint cannot check signatures yet.`;
}

/** Facts to know before a package is installed or used. */
export function reviewFacts(review: ThemeReview): StatusRow[] {
  const { publisher } = review;
  const contact = [publisher.email, publisher.url].flatMap((given) => (given ? [claimedAddress(given)] : [])).join(", ");
  return [
    { label: "Publisher", value: `${claimed(publisher.name)}${contact ? ` (${contact})` : ""}, as the package says. Not verified.` },
    { label: "Signature", value: signatureText(review.signing) },
    { label: "Source", value: originText(review) },
    { label: "Works on", value: review.platforms.map(platformName).join(", ") },
    { label: "Version", value: review.version },
    { label: "ID", value: review.id },
    { label: "License", value: claimed(review.license) },
    { label: "Size", value: sizeText(review.size) },
    { label: "SHA-256", value: review.digest },
  ];
}

/** Says so when the author does not support this system. */
export function platformWarning(review: ThemeReview): string | null {
  if (review.platforms.includes(review.host)) return null;
  return `Its author does not support ${platformName(review.host)}, the system you are on.`;
}

/** A name that borrows Glint's: "official" is a word, not a check. */
export function nameWarning(review: ThemeReview, official = false): string | null {
  if (official) return null;
  if (!/official|glint/i.test(`${review.id} ${review.name} ${review.publisher.name}`)) return null;
  if (originText(review) === "Comes with Glint") return null;
  return "“Official” or “Glint” in a name proves nothing. Glint has not checked this package.";
}

const HOST_STATUS: Record<CapabilityNotice["status"], (reason: string) => string> = {
  blocking: () => "This system does not offer it, so the theme cannot be used here.",
  disabled: () => "This system does not offer it; that part of the theme stays off.",
  limited: (reason) => `Limited on this system (${reason}).`,
  fallback: (reason) => `Uses ${reason} instead on this system.`,
};

export interface PermissionView {
  id: string;
  reason: string;
  /** Required, how sensitive, and whether it reaches the system's settings. */
  about: string;
  granted: boolean;
  /** What this system makes of it, when that is not simply "available". */
  host: string | null;
}

export function permissionViews(review: ThemeReview): PermissionView[] {
  const notices = new Map(review.capability_notices?.map((notice) => [notice.id, notice]));
  return review.permissions.map((permission) => {
    const notice = notices.get(permission.id);
    return {
      id: permission.id,
      reason: permission.reason,
      about: aboutPermission(permission),
      granted: permission.granted,
      host: notice ? HOST_STATUS[notice.status](notice.reason) : null,
    };
  });
}

export function aboutPermission({ role, sensitivity, os_setting }: PermissionInfo): string {
  return [
    role === "required" ? "Required" : "Optional",
    `${sensitivity} sensitivity`,
    ...(os_setting ? ["changes a system setting"] : []),
  ].join(", ");
}

/** How to take permissions back. */
export function revokeText(review: ThemeReview): string {
  const granted = review.permissions.some((permission) => permission.granted);
  return granted
    ? `The granted permissions count for this exact release in the profile ${review.profile_id}. To revoke them, remove the theme: its permissions go with it.`
    : "Installing or using a theme grants none of these. A permission counts for one exact release in one profile. To revoke it, remove the theme: its permissions go with it.";
}

/** The class of these says something that does not fit; their own text does. */
const OWN_WORDS: Record<string, string> = {
  GLINT_INSTALL_NOT_AS_REVIEWED: "The file is not the one you reviewed any more. Add it again to see what is in it now.",
  GLINT_INSTALL_PINNED: "It is pinned. Unpin it first.",
};

/** What went wrong and what to do about it. */
export function problemText(problem: Problem): string {
  const text = OWN_WORDS[problem.code] ?? failureText(problem.failure) ?? problem.message;
  // Something did change then, whatever the class of the failure says.
  const moved = problem.moved_profiles?.length ? ` ${movedText(problem.moved_profiles)}` : "";
  return `${text}${moved}`;
}

/** What a removal with a fallback did to the profiles. */
export function movedText(profiles: string[]): string {
  return `No longer used by ${profiles.join(", ")}: the default theme, or the profile's own, takes its place.`;
}
