// The Customize page: profiles that mix themes per surface (PRF-004).

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { reviewAsk, surfaceAsk } from "../src/customize/asks.tsx";
import { surfacesOf } from "../src/customize/CustomizePage.tsx";
import { reviewFacts } from "../src/installed/words.ts";
import { CustomizeModel, type Lender } from "../src/customize/model.ts";
import type { Bridge, Profile } from "../src/ipc.ts";
import { fakeBridge, INVALID, MIDNIGHT, themeOf } from "./fake-bridge.ts";

const GLASS = { ...MIDNIGHT, id: "dev.example.glass", name: "Glass", version: "1.0.0", digest: "b".repeat(64) };

/** A core with one profile and two themes. */
function core(): { bridge: Bridge; reviews: string[]; work: () => Profile } {
  const reviews: string[] = [];
  let work: Profile = {
    id: "work",
    name: "Work",
    active: false,
    revision: 1,
    base_theme: { id: MIDNIGHT.id, version: MIDNIGHT.version },
    surfaces: {},
    locked: [],
  };
  const surfaces: Record<string, string[]> = { [MIDNIGHT.digest]: ["dock", "panel"], [GLASS.digest]: ["dock"] };
  const themes = [MIDNIGHT, GLASS];
  const bridge = fakeBridge({
    profiles: async () => ({ ok: true, value: { profiles: [work] } }),
    themes: async () => ({ ok: true, value: { packages: themes.map((theme) => themeOf(theme)), active: null } }),
    review: async (target) => {
      const theme = themes.find(({ digest }) => "digest" in target && digest === target.digest);
      if (theme === undefined) return { ok: false, problem: INVALID };
      reviews.push(theme.id);
      return { ok: true, value: { ...theme, surfaces: surfaces[theme.digest] } };
    },
    setSurface: async (_profile, surface, theme) => {
      const { [surface]: _, ...rest } = work.surfaces;
      const from = themes.find(({ digest }) => digest === theme);
      work = { ...work, surfaces: from ? { ...rest, [surface]: { id: from.id, version: from.version } } : rest };
      return { ok: true, value: { profile: work, warnings: ["work/profile.json was replaced"] } };
    },
    createProfile: async () => ({ ok: false, problem: { ...INVALID, code: "GLINT_INSTALL_PROFILE_EXISTS", failure: undefined } }),
  });
  return { bridge, reviews, work: () => work };
}

const lender = (name: string, surfaces: string[], digest: string): Lender => ({ digest, id: `dev.example.${name}`, version: "1.0.0", name, surfaces });

describe("customize", () => {
  it("changes only the surface that was asked for, and gives it back", async () => {
    const { bridge, reviews, work } = core();
    const model = new CustomizeModel(bridge);
    await model.load();
    const [profile] = model.snapshot().profiles ?? [];
    if (profile === undefined) throw new Error("no profile");
    expect(surfacesOf(profile, model.snapshot().lenders)).toEqual([
      { id: "dock", from: "dev.example.midnight 1.2.0", own: true },
      { id: "panel", from: "dev.example.midnight 1.2.0", own: true },
    ]);
    model.ask({ kind: "surface", profile, surface: "dock" });
    await model.setSurface(profile, "dock", GLASS.digest);
    expect(model.snapshot()).toMatchObject({
      question: null,
      notice: { kind: "done", text: "Dock of work comes from dev.example.glass 1.0.0 now. work/profile.json was replaced" },
    });
    expect(surfacesOf(work(), model.snapshot().lenders)).toEqual([
      { id: "dock", from: "dev.example.glass 1.0.0", own: false },
      { id: "panel", from: "dev.example.midnight 1.2.0", own: true },
    ]);
    await model.setSurface(work(), "dock", null);
    expect(model.snapshot().notice).toMatchObject({ text: expect.stringContaining("comes from the profile's own theme now.") });
    // What a release has never changes, so it is asked for once.
    expect(reviews).toEqual([MIDNIGHT.id, GLASS.id]);
  });

  it("offers only themes that have the surface", () => {
    const profile: Profile = {
      id: "work",
      name: "Work",
      active: true,
      revision: 1,
      base_theme: { id: "dev.example.mono", version: "1.0.0" },
      surfaces: { dock: { id: "dev.example.glass", version: "1.0.0" } },
      locked: [],
    };
    const lenders = [lender("mono", ["dock"], "m"), lender("glass", ["dock"], "g"), lender("toast", ["notification"], "t"), lender("slab", ["dock"], "s")];
    const none = async () => {};
    expect(surfaceAsk({ kind: "surface", profile, surface: "dock" }, lenders, none).choices?.map(({ text }) => text)).toEqual([
      "The profile's own theme, dev.example.mono 1.0.0",
      "slab 1.0.0 (dev.example.slab)",
    ]);
    expect(surfaceAsk({ kind: "surface", profile, surface: "panel" }, lenders, none).description).toBe("No other installed theme can give this surface.");
  });

  it("tells two themes with the same name and version apart", () => {
    const profile: Profile = { id: "work", name: "work", active: false, revision: 1, base_theme: { id: "dev.example.mono", version: "1.0.0" }, surfaces: {}, locked: [] };
    const twins = [lender("glass", ["dock"], "g"), { ...lender("glass", ["dock"], "x"), id: "dev.other.glass" }];
    const choices = surfaceAsk({ kind: "surface", profile, surface: "dock" }, twins, async () => {}).choices;
    expect(choices?.map(({ key, text }) => [key, text])).toEqual([
      ["g", "glass 1.0.0 (dev.example.glass)"],
      ["x", "glass 1.0.0 (dev.other.glass)"],
    ]);
  });

  it("leaves out versions that the core refuses, and says so", () => {
    const profile: Profile = {
      id: "work",
      name: "work",
      active: false,
      revision: 1,
      base_theme: { id: "dev.example.mono", version: "1.0.0" },
      surfaces: { dock: { id: "dev.example.glass", version: "1.0.0" }, panel: { id: "dev.example.slab", version: "1.0.0" } },
      locked: [],
    };
    const lenders = ["mono", "glass", "slab"].map((name) => ({ ...lender(name, ["dock"], name), version: "2.0.0" }));
    const { choices, description } = surfaceAsk({ kind: "surface", profile, surface: "dock" }, lenders, async () => {});
    // Only the dock uses glass, so it can move to the other version.
    expect(choices?.map(({ text }) => text)).toEqual(["The profile's own theme, dev.example.mono 1.0.0", "glass 2.0.0 (dev.example.glass)"]);
    expect(description).toContain("a profile takes one version of each");
  });

  it("keeps an existing profile and says so", async () => {
    const { bridge } = core();
    const model = new CustomizeModel(bridge);
    await model.load();
    const before = model.snapshot().profiles;
    await model.create("work", "default");
    expect(model.snapshot().notice).toMatchObject({ kind: "failed", text: "work was not created." });
    expect(model.snapshot().profiles).toEqual(before);
  });
});

/** The same core, where `work` is not in use yet and another profile shows `shown`. */
function other(shown: string[]): ReturnType<typeof core> & { calls: string[] } {
  const base = core();
  const calls: string[] = [];
  let used = false;
  const bridge: Bridge = {
    ...base.bridge,
    profiles: async () => ({
      ok: true,
      value: {
        profiles: [
          { ...base.work(), active: used },
          { id: "home", name: "home", active: !used, revision: 1, base_theme: null, surfaces: {}, locked: shown.map((digest) => ({ id: "x", version: "1.0.0", digest })) },
        ],
      },
    }),
    activateProfile: async (profile) => {
      calls.push(`use ${profile}`);
      used = true;
      return { ok: true, value: { package: themeOf(MIDNIGHT), active: { profile_id: profile, digest: MIDNIGHT.digest, revision: 2 } } };
    },
    setSurface: async (profile, surface, theme) => {
      calls.push(`${surface} ${theme?.slice(0, 1) ?? "back"}`);
      return base.bridge.setSurface(profile, surface, theme);
    },
  };
  return { ...base, bridge, calls };
}

describe("themes that come into use", () => {
  const nothing = async () => {};

  it("shows what the Installed page shows before a profile is used", async () => {
    const { bridge, calls } = other([]);
    const model = new CustomizeModel(bridge);
    await model.load();
    const [work] = model.snapshot().profiles ?? [];
    if (work === undefined) throw new Error("no profile");
    await model.use(work);
    expect(calls).toEqual([]);
    const { question } = model.snapshot();
    if (question?.kind !== "review") throw new Error("no review");
    expect(question.reviews.map(({ id }) => id)).toEqual([MIDNIGHT.id]);
    const ask = reviewAsk(question, nothing);
    expect(ask.title).toBe("Use work?");
    const html = renderToStaticMarkup(<>{ask.details}</>);
    for (const { label, value } of reviewFacts({ ...MIDNIGHT, profile_id: "work" })) {
      expect(html).toContain(label);
      expect(html).toContain(value);
    }
    for (const { id, reason } of MIDNIGHT.permissions) {
      expect(html).toContain(id);
      expect(html).toContain(reason);
    }
    expect(html).toContain("How to revoke");
    // Closing it changes nothing.
    model.dismiss();
    await model.confirm();
    expect(calls).toEqual([]);
    await model.use(work);
    await model.confirm();
    expect(calls).toEqual(["use work"]);
    expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "done", text: "work is in use." } });
  });

  it("asks nothing when every theme is in use already", async () => {
    const { bridge, calls } = other([MIDNIGHT.digest]);
    const model = new CustomizeModel(bridge);
    await model.load();
    const [work] = model.snapshot().profiles ?? [];
    if (work === undefined) throw new Error("no profile");
    await model.use(work);
    expect(calls).toEqual(["use work"]);
  });

  it("asks before a surface of the profile in use gets a new theme, and not for another profile", async () => {
    const { bridge, calls } = other([MIDNIGHT.digest]);
    const model = new CustomizeModel(bridge);
    await model.load();
    const [idle] = model.snapshot().profiles ?? [];
    if (idle === undefined) throw new Error("no profile");
    await model.setSurface(idle, "dock", GLASS.digest);
    expect(calls).toEqual(["dock b"]);
    await model.setSurface(idle, "dock", null);
    await model.use(idle);
    calls.length = 0;

    model.ask({ kind: "surface", profile: idle, surface: "dock" });
    await model.setSurface(idle, "dock", GLASS.digest);
    expect(calls).toEqual([]);
    const { question } = model.snapshot();
    if (question?.kind !== "review") throw new Error("no review");
    expect(question.reviews.map(({ id }) => id)).toContain(GLASS.id);
    expect(reviewAsk(question, nothing).title).toBe("Change Dock of work?");
    await model.confirm();
    expect(calls).toEqual(["dock b"]);
    expect(model.snapshot().question).toBeNull();
  });

  it("asks again when another theme got in while the user was reading", async () => {
    const { bridge, calls, work } = other([]);
    const model = new CustomizeModel(bridge);
    await model.load();
    await model.use(work());
    // Another client gives the dock to a theme that nobody reviewed.
    await bridge.setSurface("work", "dock", GLASS.digest);
    calls.length = 0;
    await model.confirm();
    expect(calls).toEqual([]);
    expect(model.snapshot().question).toMatchObject({ kind: "review", again: true, reviews: [{ id: MIDNIGHT.id }, { id: GLASS.id }] });
    await model.confirm();
    expect(calls).toEqual(["use work"]);
  });

  it("uses nothing that cannot be reviewed", async () => {
    const { bridge, calls, work } = other([]);
    const model = new CustomizeModel({ ...bridge, review: async () => ({ ok: false, problem: INVALID }) });
    await model.use(work());
    expect(calls).toEqual([]);
    expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "failed", problem: INVALID } });
    const empty = new CustomizeModel({ ...bridge, themes: async () => ({ ok: true, value: { packages: [], active: null } }) });
    await empty.use(work());
    expect(calls).toEqual([]);
    expect(empty.snapshot().notice).toMatchObject({ problem: { code: "GLINT_INSTALL_NOT_INSTALLED" } });
  });

  it("reads the lists when it is asked to check again", async () => {
    const { bridge } = core();
    let up = false;
    const down = { ok: false, problem: { ...INVALID, category: "unavailable" } } as const;
    const model = new CustomizeModel({ ...bridge, profiles: async () => (up ? bridge.profiles() : down) });
    await model.load();
    expect(model.snapshot()).toMatchObject({ profiles: null, problem: { category: "unavailable" } });
    up = true;
    await model.load();
    expect(model.snapshot()).toMatchObject({ profiles: [{ id: "work" }], problem: null });
  });
});
