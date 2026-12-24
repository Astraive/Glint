// MGR-013: a registry that wants to be more than it is. Its words stay text, its
// pictures become a reason, and no name makes it Glint's. How pictures are
// decoded is tested in src-tauri (src/picture.rs and tests/discover.rs), with the
// same registry.

import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App } from "../src/App.tsx";
import { claimed } from "../src/claimed.ts";
import { lenderText, Reviews } from "../src/customize/asks.tsx";
import { DiscoverModel } from "../src/discover/model.ts";
import { borrowedName, sourceBadge } from "../src/discover/words.ts";
import { ReviewDetails } from "../src/installed/QuestionDialog.tsx";
import type { Offer, RegistryList } from "../src/ipc.ts";
import { fakeBridge, MIDNIGHT } from "./fake-bridge.ts";

const read = (path: string) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), "utf8");

interface Index {
  name: string;
  packages: { id: string; name: string; version: string; platforms: string[] }[];
}
const hostile: Index = JSON.parse(read("./fixtures/hostile-registry.json"));

const LIST: RegistryList = {
  name: "friend",
  url: "https://github.com/friend/themes.git",
  default: false,
  official: false,
  title: hostile.name,
  state: "updated",
  synced_at: 0,
  problem: null,
  themes: hostile.packages.map(({ id, name, version, platforms }) => ({ id, name, version, platforms })),
};

describe("a hostile registry", () => {
  const html = renderToStaticMarkup(
    <App bridge={fakeBridge()} initialArea="discover" initialDiscover={{ discovered: { host: "windows", registries: [LIST] } }} firstRun={false} />,
  );

  it("gets its markup shown as text", () => {
    expect(html).toContain("&lt;img src=x onerror=&quot;alert(1)&quot;&gt; Official Default");
    expect(html).toContain("Glint Library &lt;b&gt;official&lt;/b&gt;");
    // No element, link or address of its own reaches the page.
    expect(html).not.toMatch(/<img|<b>|href=|onerror="/);
  });

  it("gets no badge, whatever it calls itself", () => {
    expect(sourceBadge(LIST).text).toBe("External source");
    expect(html).toContain("External source");
    expect(html).not.toContain("Glint&#x27;s registry");
    expect(html).toContain("prove nothing. Glint has not checked this theme.");
    // Only the bridge says so, which compares addresses.
    const official = { ...LIST, official: true };
    expect(sourceBadge(official).text).toBe("Glint's registry");
    for (const theme of LIST.themes) {
      expect(borrowedName(LIST, theme)).not.toBeNull();
      expect(borrowedName(official, theme)).toBeNull();
    }
  });

  it("cannot flood, turn or hide the words around its own", () => {
    const long = LIST.themes[1]?.name ?? "";
    expect(long.length).toBeGreaterThan(100);
    expect(html).not.toContain(long);
    expect(claimed(long).length).toBeLessThanOrEqual(80);
    expect(claimed(long).endsWith("…")).toBe(true);
    expect(claimed("Mono\u202Egnilaever\u202C\u200B\u2066x\u2069\u0007")).toBe("Monognilaeverx");
    expect(claimed("a\n\n\u2028b\t c")).toBe("a b c");
    expect(claimed(`a${"\u0301".repeat(50)}b`)).toBe("a\u0301\u0301b");
    expect(claimed("é 夜 🌙", 3)).toBe("é…");
  });
});

describe("a hostile package", () => {
  it("cannot do so in the review of a profile's themes or on the way to a download either", async () => {
    const name = "Mono\u202Egnilaever\u2066\n";
    const plain = "Monognilaever 1.2.0";
    const review = { ...MIDNIGHT, name };
    expect(lenderText({ digest: "d", id: "a.b", version: "1.2.0", name, surfaces: [] })).toBe(`${plain} (a.b)`);
    const shown = renderToStaticMarkup(<Reviews reviews={[review]} />);
    expect(shown).toContain(`aria-label="${plain}"><h3>${plain}</h3>`);
    expect(shown).not.toMatch(/[\u202E\u2066]/);

    const [theme] = LIST.themes;
    if (theme === undefined) throw new Error("the registry lists nothing");
    const entry = { key: "friend/a", registry: LIST, theme: { ...theme, name, version: "1.2.0" } };
    const offers: Offer[] = [];
    const works = fakeBridge({ discoverGet: async () => ({ ok: true, value: { id: 1, name: "theme.glint" } }) });
    await new DiscoverModel(works, (offer) => offers.push(offer)).get(entry);
    expect(offers).toEqual([{ id: 1, name: plain }]);
    const problem = { code: "GLINT_SOURCE_HASH_MISMATCH", category: "failure" as const, message: "another file" };
    const fails = new DiscoverModel(fakeBridge({ discoverGet: async () => ({ ok: false, problem }) }), () => {});
    await fails.get(entry);
    expect(fails.snapshot().notice?.text).toBe("Monognilaever was not downloaded. Nothing changed.");
  });

  it("shows its whole address as text and nothing to press", () => {
    const url = `https://github.com.${"a".repeat(200)}.example.org/login`;
    const html = renderToStaticMarkup(
      <ReviewDetails
        review={{
          ...MIDNIGHT,
          name: "x".repeat(500),
          description: `<script>alert(1)</script>${"y".repeat(5000)}`,
          publisher: { name: `<a href="https://example.org">Glint</a>${"z".repeat(500)}`, url },
          license: "<style>*{display:none}</style>",
        }}
      />,
    );
    expect(html).toContain(url);
    expect(html).not.toMatch(/<a |<script|<style|<button|href="/);
    expect(html).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expect(html).not.toContain("y".repeat(700));
    expect(html).not.toContain("z".repeat(100));
    expect(html).toContain("in a name proves nothing");
  });
});

describe("the page", () => {
  it("fetches nothing itself, not even a picture", () => {
    const config = JSON.parse(read("../src-tauri/tauri.conf.json"));
    const csp = JSON.stringify(config.app.security.csp);
    expect(csp).toContain('"default-src":"\'none\'"');
    expect(csp).toContain('"img-src":"\'self\' blob:"');
    expect(csp).not.toMatch(/https:|\*/);
    const src = fileURLToPath(new URL("../src", import.meta.url));
    for (const file of readdirSync(src, { recursive: true, encoding: "utf8" })) {
      if (!/\.tsx?$/.test(file)) continue;
      const text = readFileSync(`${src}/${file}`, "utf8");
      expect(text, file).not.toMatch(/\bfetch\(|XMLHttpRequest|new Image\(|WebSocket|EventSource|sendBeacon/);
      // The only picture on a page is the one the bridge has drawn again.
      for (const [, source] of text.matchAll(/<img[^>]*?src=(\S+)/g)) expect(source, file).toBe("{picture.url}");
    }
  });
});
