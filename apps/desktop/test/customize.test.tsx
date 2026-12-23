// The Customize page: profiles that mix themes per surface (PRF-004).

import { describe, expect, it } from "vitest";
import { surfaceAsk, surfacesOf } from "../src/customize/CustomizePage.tsx";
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
      "slab 1.0.0",
    ]);
    expect(surfaceAsk({ kind: "surface", profile, surface: "panel" }, lenders, none).description).toBe("No other installed theme has this surface.");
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
