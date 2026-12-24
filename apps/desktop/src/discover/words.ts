// The words of the Discover page (MGR-005). Pure, so that an old list is
// never worded as a current one and an ID never as a checked author.

import { claimed } from "../claimed.ts";
import { platformName } from "../installed/words.ts";
import type { Discovered, InstalledTheme, ListedTheme, RegistryList, SourceFound } from "../ipc.ts";
import { plural, type Tone } from "../status.ts";

/** One theme of the gallery with the registry that lists it. */
export interface GalleryEntry {
  /** Unique on the page. */
  key: string;
  registry: RegistryList;
  theme: ListedTheme;
}

/** The last part of an ID, `mono` of `official.mono`. */
function shortName(id: string): string {
  return id.slice(id.lastIndexOf(".") + 1);
}

/**
 * The themes whose name or ID has every word of `query`, in the order that
 * `glint theme search` gives them: called exactly that, then starting with it,
 * then the others.
 */
export function gallery(registries: readonly RegistryList[], query: string): GalleryEntry[] {
  const wanted = query.trim().toLowerCase();
  const words = wanted.split(/\s+/).filter(Boolean);
  const rank = ({ id, name }: ListedTheme): number => {
    const names = [name.toLowerCase(), shortName(id)];
    if (id === wanted || names.includes(wanted)) return 0;
    return names.some((each) => each.startsWith(wanted)) ? 1 : 2;
  };
  return registries
    .flatMap((registry) => registry.themes.map((theme) => ({ key: `${registry.name}/${theme.id}`, registry, theme })))
    .filter(({ theme }) => words.every((word) => theme.name.toLowerCase().includes(word) || theme.id.includes(word)))
    .sort((a, b) => rank(a.theme) - rank(b.theme));
}

export interface Badge {
  text: string;
  tone: Tone;
}

/** The systems a theme is for; first whether this one is among them. */
export function platformBadges({ platforms }: ListedTheme, host: string): Badge[] {
  const here = platforms.includes(host);
  return [
    { text: here ? platformName(host) : `Not for ${platformName(host)}`, tone: here ? "ok" : "down" },
    ...platforms.filter((platform) => platform !== host).map((platform): Badge => ({ text: platformName(platform), tone: "ok" })),
  ];
}

/** An index names no author, only the ID, whose first part is the author's own claim. */
export function authorText({ id }: ListedTheme): string {
  return `By ${id.slice(0, id.lastIndexOf("."))}, as its ID says. Not verified.`;
}

/** The name on this computer decides; what a registry calls itself stands beside it. */
export function sourceText({ name, title }: RegistryList): string {
  return title === null || title === name ? `From ${name}` : `From ${name}, which calls itself “${claimed(title)}”`;
}

/** Glint's own registry is told by its address. No name, ID or title makes one official. */
export function sourceBadge({ official }: RegistryList): Badge {
  return official ? { text: "Glint's registry", tone: "ok" } : { text: "External source", tone: "attention" };
}

/** A name or ID from elsewhere that borrows Glint's. */
export function borrowedName({ official }: RegistryList, { id, name }: ListedTheme): string | null {
  if (official || !/official|glint|verified/i.test(`${id} ${name}`)) return null;
  return "Words like “official” or “verified” in a name prove nothing. Glint has not checked this theme.";
}

/** Why a theme cannot be installed from here, or null when it can. */
export function obstacle(theme: ListedTheme, host: string): string | null {
  if (!theme.platforms.includes(host)) return `It is not made for ${platformName(host)}, the system you are on.`;
  return null;
}

/** Whether exactly this release is installed, as far as its name and version tell. */
export function isInstalled({ id, version }: ListedTheme, installed: readonly InstalledTheme[]): boolean {
  return installed.some((theme) => theme.id === id && theme.version === version);
}

export function ageText(seconds: number, now: number): string {
  const age = Math.max(0, now - seconds);
  for (const [size, unit] of [
    [86_400, "day"],
    [3600, "hour"],
    [60, "minute"],
  ] as const) {
    if (age >= size) return `${plural(Math.floor(age / size), unit)} ago`;
  }
  return "just now";
}

export interface SourceState {
  tone: Tone;
  text: string;
}

/** How current a registry's list is. */
export function sourceState({ state, synced_at, problem, themes }: RegistryList, now: number): SourceState {
  const read = synced_at === null ? "" : ` from ${ageText(synced_at, now)}`;
  const count = plural(themes.length, "theme");
  if (state === null) {
    return problem === null
      ? { tone: "attention", text: "Not read yet." }
      : { tone: "down", text: "Not reachable, and there is no earlier list on this computer." };
  }
  if (problem !== null) return { tone: "attention", text: `Not reachable. ${count} in the list${read}.` };
  return { tone: "ok", text: `${count}, list${read}.` };
}

/** Every registry failed to answer; some may still have an old list. */
export function isOffline({ registries }: Discovered): boolean {
  return registries.length > 0 && registries.every(({ problem }) => problem !== null);
}

export function headlineOf(discovered: Discovered | null, failed: boolean, looking: boolean): string {
  if (discovered === null) return failed ? "Registries not known" : "Looking for themes...";
  const count = discovered.registries.reduce((sum, { themes }) => sum + themes.length, 0);
  if (isOffline(discovered)) return "Offline";
  if (count > 0) return plural(count, "theme");
  return looking ? "Looking for themes..." : "No themes listed";
}

/** What the page says below its headline. */
export function leadOf(discovered: Discovered | null, failed: boolean): string {
  if (discovered === null) {
    return failed ? "Your configuration could not be read, so Glint does not know where to look. You can still install a .glint file you have." : "Reading the lists on this computer first.";
  }
  if (isOffline(discovered)) {
    return discovered.registries.some(({ state }) => state !== null)
      ? "No registry answers. Below is what they listed the last time. You can still install a .glint file you have."
      : "No registry answers, and none was read before. You can still install a .glint file you have.";
  }
  return "Themes your registries list. Glint reads small lists only; a picture or a theme is fetched when you ask for it, and nothing is installed before you saw its review.";
}

/** A name for a new registry, from its address: letters, digits and hyphens. */
export function registryName(address: string): string {
  const [, owner = ""] = address.replace(/^https:\/\//, "").split("/");
  return owner.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "registry";
}

/** What is at an address, before anything is downloaded. All of it is the owner's word. */
export function foundFacts(found: SourceFound): { label: string; value: string }[] {
  const { kind, source_kind, address, host, reference, directory, id, version, name, themes } = found;
  const what =
    kind === "registry"
      ? `A registry with ${plural(themes ?? 0, "theme")}`
      : id !== null
        ? `The theme ${id} ${version ?? ""}`.trim()
        : source_kind === "git"
          ? "A Git repository. What is in it is only known after the download."
          : "A file. What is in it is only known after the download.";
  return [
    { label: "What", value: what },
    ...(name === null ? [] : [{ label: "Calls itself", value: claimed(name) }]),
    { label: "Address", value: address },
    { label: "Server", value: host },
    ...(source_kind === "git" ? [{ label: "Version", value: reference === null ? "The newest on its default branch" : `The branch, tag or commit ${reference}` }] : []),
    ...(directory === null ? [] : [{ label: "Folder", value: directory }]),
  ];
}
