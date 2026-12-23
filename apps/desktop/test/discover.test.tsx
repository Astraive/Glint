// The Discover page (MGR-005): what a listed theme says about itself, what is
// left without a network, and that a picked theme is only put on offer. The
// registry client behind it is tested in src-tauri/tests/discover.rs.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App } from "../src/App.tsx";
import { DiscoverModel, type DiscoverState } from "../src/discover/model.ts";
import { ageText, authorText, gallery, obstacle, platformBadges, sourceState, sourceText } from "../src/discover/words.ts";
import type { Bridge, Discovered, ListedTheme, Offer, Problem, RegistryList } from "../src/ipc.ts";
import { fakeBridge, themeOf, MIDNIGHT } from "./fake-bridge.ts";

const NOW = Date.now() / 1000;
const DAY = 86_400;

const OFFLINE: Problem = {
  code: "GLINT_REGISTRY_OFFLINE",
  category: "unavailable",
  message: "the server cannot be reached",
  failure: "download-failed",
};

function theme(id: string, name: string, change: Partial<ListedTheme> = {}): ListedTheme {
  return { id, name, version: "1.0.0", platforms: ["windows", "linux", "macos"], ...change };
}

const MONO = theme("official.mono", "Mono");
const CARBON = theme("official.carbon", "Carbon", { platforms: ["linux"] });
const MONOLITH = theme("official.monolith", "Dark Monolith");

const OFFICIAL: RegistryList = {
  name: "official",
  url: "https://github.com/Astraive/glint-library.git",
  default: true,
  official: true,
  title: "Glint Library",
  state: "unchanged",
  synced_at: NOW - 3 * DAY,
  problem: null,
  themes: [CARBON, MONOLITH, MONO],
};
const FRIEND: RegistryList = {
  ...OFFICIAL,
  name: "a-friend",
  url: "https://github.com/friend/themes.git",
  default: false,
  official: false,
  title: null,
  state: null,
  synced_at: null,
  problem: OFFLINE,
  themes: [],
};
const STALE: RegistryList = { ...OFFICIAL, state: "stale", problem: OFFLINE };

function page(discovered: Discovered | null, change: Partial<DiscoverState> = {}): string {
  return renderToStaticMarkup(<App bridge={fakeBridge()} initialArea="discover" initialDiscover={{ discovered, ...change }} firstRun={false} />);
}

const online = (...registries: RegistryList[]): Discovered => ({ host: "windows", registries });

describe("a listed theme", () => {
  it("says which systems it is for, whose ID it has and who lists it", () => {
    const html = page(online(OFFICIAL, FRIEND), { installed: [themeOf({ ...MIDNIGHT, id: "official.mono", version: "1.0.0" })] });
    expect(html).toContain("3 themes");
    expect(html).toContain("By official, as its ID says. Not verified.");
    expect(html).toContain("From official, which calls itself “Glint Library”");
    expect(html).toContain("Glint&#x27;s registry");
    expect(html).toContain("Not for Windows");
    expect(html).toContain("Installed already.");
    // The button that would not work is off and says why.
    expect(html).toMatch(/<button[^>]*aria-label="Get Carbon 1\.0\.0"[^>]*disabled=""/);
    expect(html).toContain("It is not made for Windows, the system you are on.");
    expect(html).not.toMatch(/<button[^>]*aria-label="Get Mono 1\.0\.0"[^>]*disabled=""/);
    // No picture is fetched to show the list.
    expect(html).not.toContain("<img");
    expect(html).not.toContain("Not built yet");
  });

  it("tells systems apart by more than a word", () => {
    expect(platformBadges(CARBON, "windows")).toEqual([
      { text: "Not for Windows", tone: "down" },
      { text: "Linux", tone: "ok" },
    ]);
    expect(platformBadges(MONO, "linux").map(({ text }) => text)).toEqual(["Linux", "Windows", "macOS"]);
    expect(obstacle(MONO, "windows")).toBeNull();
    expect(authorText(theme("dev.example.midnight", "Midnight"))).toContain("By dev.example,");
    expect(sourceText(FRIEND)).toBe("From a-friend");
  });

  it("is found by its name or ID, the closest first", () => {
    const found = (query: string) => gallery([OFFICIAL], query).map((entry) => entry.theme.name);
    expect(found("")).toEqual(["Carbon", "Dark Monolith", "Mono"]);
    expect(found(" MONO ")).toEqual(["Mono", "Dark Monolith"]);
    expect(found("dark mono")).toEqual(["Dark Monolith"]);
    expect(found("official.carbon")).toEqual(["Carbon"]);
    expect(found("nothing")).toEqual([]);
    expect(page(online(OFFICIAL), { query: "nothing" })).toContain("No theme matches.");
  });
});

describe("without a network", () => {
  it("lists what was listed the last time, with its age, and offers a local file", () => {
    const html = page(online(STALE, FRIEND));
    expect(html).toContain(">Offline</h2>");
    expect(html).toContain("Below is what they listed the last time. You can still install a .glint file you have.");
    expect(html).toContain("Not reachable. 3 themes in the list from 3 days ago.");
    expect(html).toContain("Not reachable, and there is no earlier list on this computer.");
    expect(html).toContain("GLINT_REGISTRY_OFFLINE");
    expect(html).toContain(">Mono</h3>");
    expect(html).toContain(">Choose a file</button>");
  });

  it("does not make up a list when there never was one", () => {
    const html = page(online(FRIEND));
    expect(html).toContain("No registry answers, and none was read before.");
    expect(html).not.toContain("Listed themes");
    expect(html).toContain(">Choose a file</button>");
  });

  it("is not claimed while one registry answers", () => {
    expect(page(online(OFFICIAL, FRIEND))).not.toContain(">Offline</h2>");
    expect(sourceState(OFFICIAL, NOW)).toEqual({ tone: "ok", text: "3 themes, list from 3 days ago." });
    expect(sourceState({ ...FRIEND, problem: null }, NOW).text).toBe("Not read yet.");
    expect([0, 90, 7200, 2 * DAY].map((age) => ageText(NOW - age, NOW))).toEqual(["just now", "1 minute ago", "2 hours ago", "2 days ago"]);
  });

  it("says when the configuration is the reason", () => {
    const html = page(null, { problem: { code: "GLINT_REGISTRY_INVALID_CONFIG", category: "failure", message: "line 3: expected a table" } });
    expect(html).toContain("Registries not known");
    expect(html).toContain("line 3: expected a table");
  });
});

describe("the page's model", () => {
  function setup(own: Partial<Bridge>) {
    const offers: Offer[] = [];
    const model = new DiscoverModel(fakeBridge(own), (offer) => offers.push(offer));
    return { model, offers };
  }

  it("shows this computer's lists before it asks a registry", async () => {
    const seen: (string | null)[] = [];
    const { model } = setup({
      discover: async (mode) => {
        seen.push(mode, model.snapshot().discovered?.registries[0]?.state ?? null);
        return { ok: true, value: online(mode === "cached" ? { ...OFFICIAL, state: "cached" } : OFFICIAL) };
      },
    });
    await model.load();
    expect(seen).toEqual(["cached", null, "current", "cached"]);
    expect(model.snapshot()).toMatchObject({ looking: false, discovered: online(OFFICIAL) });
    await model.refresh();
    expect(seen.at(-2)).toBe("refresh");
  });

  it("keeps the last list when a later question fails", async () => {
    let answers = 0;
    const { model } = setup({
      discover: async () => {
        answers += 1;
        return answers < 3 ? { ok: true, value: online(OFFICIAL) } : { ok: false, problem: OFFLINE };
      },
    });
    await model.load();
    await model.refresh();
    expect(model.snapshot()).toMatchObject({ discovered: online(OFFICIAL), problem: OFFLINE });
  });

  it("puts a picked theme on offer and says why when it cannot", async () => {
    const entry = { key: "official/official.mono", registry: OFFICIAL, theme: MONO };
    const asked: string[][] = [];
    const works = setup({
      discoverGet: async (...what) => {
        asked.push(what);
        return { ok: true, value: { id: 4, name: "official.mono-1.0.0.glint" } };
      },
    });
    await works.model.get(entry);
    expect(asked).toEqual([["official", "official.mono", "1.0.0"]]);
    expect(works.offers).toEqual([{ id: 4, name: "Mono 1.0.0" }]);

    const fails = setup({ discoverGet: async () => ({ ok: false, problem: { ...OFFLINE, code: "GLINT_SOURCE_HASH_MISMATCH", failure: "hash-mismatch" } }) });
    await fails.model.get(entry);
    expect(fails.offers).toEqual([]);
    expect(fails.model.snapshot().notice).toMatchObject({ kind: "failed", text: "Mono was not downloaded. Nothing changed." });
  });
});
