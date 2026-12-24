// The profile editor (MGR-007): a draft that changes nothing until it is
// applied, what it would change, and which theme every surface comes from and
// why. The resolver behind it is tested in crates/glint-core/tests/
// profile_editor.rs, the running window in e2e/window.mjs.

import type { SurfacePlacement } from "@glint/types/surfaces";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { EVERYWHERE, isPlaced, type ProfileDocument, sameDocument, withBase, withoutPlacement, withPlacement, withSurface, withTarget, withToken, withVisible } from "../src/customize/document.ts";
import { applyObstacle, EditorModel, type EditorState, isChanged } from "../src/customize/editor.ts";
import { pressed } from "../src/customize/LayoutEditor.tsx";
import { displaysOf, samePlace } from "../src/customize/layout.ts";
import { CustomizePage } from "../src/customize/CustomizePage.tsx";
import { CustomizeModel, type Lender } from "../src/customize/model.ts";
import { baseAsk, editorAsk, ProfileEditor } from "../src/customize/ProfileEditor.tsx";
import { changesOf, fallbackText, findingsAt, placementText, shownText, stepsOf, tokenGroups } from "../src/customize/words.ts";
import type { Finding, PlannedSurface, Problem, ProfileInspection } from "../src/ipc.ts";
import { fakeBridge, MIDNIGHT, SYSTEM } from "./fake-bridge.ts";

const MONO = { id: "dev.example.mono", version: "1.0.0" };
const GLASS = { id: "dev.example.glass", version: "1.1.0" };
const DEFAULT = { id: "official.default", version: "0.3.0" };
const OFFERED = {
  "dev.example.mono@1.0.0": ["dock", "panel"],
  "dev.example.glass@1.1.0": ["dock"],
  "official.default@0.3.0": ["launcher", "panel"],
};
const PLACES: Record<string, SurfacePlacement> = {
  dock: { kind: "floating", anchor: "bottom", monitor: "primary", width: 640, height: 64, margin: 8 },
  panel: { kind: "edge", anchor: "top", monitor: "all", height: 36, margin: 0 },
  launcher: { kind: "floating", anchor: "center", monitor: "active", width: 640, height: 480, margin: 0 },
};
const DIGESTS: Record<string, string> = { [MONO.id]: "a".repeat(64), [GLASS.id]: "b".repeat(64) };

const DOCUMENT: ProfileDocument = {
  schemaVersion: 1,
  id: "work",
  name: "Work",
  baseTheme: MONO,
  wallpaper: { path: "user-assets/wallpaper.png" },
};

/** What the core would answer for a document, as far as these tests go. */
function inspect(document: ProfileDocument, revision = 3): ProfileInspection {
  const chosen = document.surfaces?.["dock"];
  const colour = document.tokenOverrides?.["accent.default"];
  const refused = colour === "#101010";
  const surface = (id: string, layer: string, theme: typeof MONO): PlannedSurface => {
    const layout = document.layout?.[id];
    const placement = { ...PLACES[id], ...layout } as SurfacePlacement;
    return {
      layer,
      theme: { ...theme, origin: "local", digest: `sha256:${DIGESTS[theme.id] ?? "d".repeat(64)}` },
      placement,
      ...(layout ? { placementLayer: "user" } : {}),
      behavior: { focus: "none", reserveWorkArea: false, dismissOn: id === "launcher" ? ["escape"] : [], clickThrough: false },
      monitors: Object.fromEntries(
        Object.entries(document.monitors ?? {}).flatMap(([key, own]) => {
          const { visible = true, ...keys } = own[id] ?? {};
          return own[id] ? [[key, { visible: visible as boolean, layer: "monitor", placement: { ...placement, ...keys } as SurfacePlacement }]] : [];
        }),
      ),
      status: { state: "active" },
    };
  };
  const diagnostics: Finding[] = refused
    ? [{ code: "GLINT_RESOLVE_TOKEN_LOW_CONTRAST", severity: "warning", pointer: "/tokenOverrides/accent.default", surface: null }]
    : [];
  const dock = chosen ? { id: chosen.theme, version: chosen.version } : MONO;
  return {
    document,
    profile: {
      id: document.id,
      name: document.name,
      active: true,
      revision,
      base_theme: document.baseTheme ?? null,
      surfaces: chosen ? { dock } : {},
      locked: [MONO, ...(chosen ? [dock] : [])].map((theme) => ({ ...theme, digest: DIGESTS[theme.id] ?? "" })),
    },
    plan: {
      colorScheme: "dark",
      tokens: {
        "accent.default": colour === undefined || refused ? { value: "#c4c7cd", layer: "base-theme", theme: MONO.id } : { value: String(colour), layer: "user" },
        "font.family.base": { value: "system-ui, sans-serif", layer: "base-theme", theme: MONO.id },
        "space.md": { value: "12px", layer: "base-theme", theme: MONO.id },
      },
      surfaces: {
        dock: surface("dock", chosen ? "surface-override" : "base-theme", dock),
        launcher: surface("launcher", "default", DEFAULT),
        panel: surface("panel", "base-theme", MONO),
      },
      diagnostics,
    },
    offered: OFFERED,
  };
}

/** A core that keeps one profile. */
function core() {
  let stored = inspect(DOCUMENT);
  const calls: string[] = [];
  const bridge = fakeBridge({
    inspectProfile: async (_profile, document) => ({ ok: true, value: document ? { ...inspect(document), profile: { ...inspect(document).profile, revision: stored.profile.revision } } : stored }),
    saveProfile: async (revision, document) => {
      calls.push(`save ${revision}`);
      if (revision !== stored.profile.revision) return { ok: false, problem: { code: "GLINT_DAEMON_INVALID_REQUEST", category: "failure", message: "work was changed meanwhile" } };
      stored = inspect(document, revision + 1);
      return { ok: true, value: { profile: stored.profile } };
    },
    review: async (target) => {
      calls.push(`review ${"digest" in target ? target.digest.slice(0, 2) : target.offer}`);
      return { ok: true, value: { ...MIDNIGHT, name: "Glass", version: "1.1.0" } };
    },
  });
  return { bridge, calls, stored: () => stored };
}

const lender = (theme: typeof MONO, name: string, surfaces: string[]): Lender => ({ ...theme, name, surfaces, digest: DIGESTS[theme.id] ?? "c".repeat(64) });
const LENDERS = [lender(MONO, "Mono", ["dock", "panel"]), lender(GLASS, "Glass", ["dock"]), lender({ ...GLASS, version: "2.0.0" }, "Glass", ["dock"])];

const render = (state: Partial<EditorState>) => renderToStaticMarkup(<ProfileEditor model={new EditorModel(core().bridge, "work", state)} lenders={LENDERS} onLeave={() => {}} />);

const editing = (document: ProfileDocument, change: Partial<EditorState> = {}): Partial<EditorState> => ({
  stored: inspect(DOCUMENT),
  document,
  shown: inspect(document),
  past: [DOCUMENT],
  system: SYSTEM,
  ...change,
});

describe("a draft", () => {
  it("changes nothing until it is applied, and then as it was shown", async () => {
    const { bridge, calls, stored } = core();
    const model = new EditorModel(bridge, "work");
    await model.open();
    expect(applyObstacle(model.snapshot())).toBe("Nothing is changed yet.");
    await model.change((draft) => withToken(draft, "accent.default", "#dddddd"));
    expect(model.snapshot().shown?.plan.tokens["accent.default"]).toEqual({ value: "#dddddd", layer: "user" });
    expect(isChanged(model.snapshot())).toBe(true);
    expect(calls).toEqual([]);
    expect(stored().document).toEqual(DOCUMENT);

    // No theme comes into use, so nothing has to be reviewed.
    await model.apply();
    expect(calls).toEqual(["save 3"]);
    expect(stored().document.tokenOverrides).toEqual({ "accent.default": "#dddddd" });
    expect(model.snapshot()).toMatchObject({ past: [], notice: { kind: "done", text: "work is saved and in use as you see it here." } });
    expect(isChanged(model.snapshot())).toBe(false);
  });

  it("asks before a theme comes into use with it", async () => {
    const { bridge, calls } = core();
    const model = new EditorModel(bridge, "work");
    await model.open();
    await model.change((draft) => withSurface(draft, "dock", GLASS));
    await model.apply();
    expect(calls).toEqual(["review bb"]);
    expect(model.snapshot().question).toMatchObject({ kind: "review", reviews: [{ name: "Glass" }] });
    model.dismiss();
    expect(calls).toEqual(["review bb"]);
    await model.save();
    expect(calls).toEqual(["review bb", "save 3"]);
  });

  it("is kept when somebody else changed the profile", async () => {
    const { bridge, calls, stored } = core();
    const [model, other] = [new EditorModel(bridge, "work"), new EditorModel(bridge, "work")];
    await Promise.all([model.open(), other.open()]);
    await other.change((draft) => withToken(draft, "space.md", "10px"));
    await other.apply();
    await model.change((draft) => withToken(draft, "accent.default", "#dddddd"));
    await model.apply();
    expect(calls).toEqual(["save 3", "save 3"]);
    expect(model.snapshot().notice).toMatchObject({ kind: "failed", text: "work was not changed. Your draft is still here." });
    expect(model.snapshot().document?.tokenOverrides).toEqual({ "accent.default": "#dddddd" });
    expect(stored().document.tokenOverrides).toEqual({ "space.md": "10px" });
  });

  it("outlives the page it is made on, until the user leaves it", async () => {
    const model = new CustomizeModel(core().bridge);
    const page = () => renderToStaticMarkup(<CustomizePage model={model} />);
    model.edit("work");
    const { editor } = model.snapshot();
    await editor?.open();
    await editor?.change((draft) => withToken(draft, "accent.default", "#dddddd"));
    // The page is made anew each time its section is opened.
    for (const html of [page(), page()]) {
      expect(html).toContain("1 change.");
      expect(html).toContain('value="#dddddd"');
      expect(html).toMatch(/<button(?![^>]*disabled)[^>]*>Undo<\/button>/);
    }
    await model.leave();
    expect(page()).not.toContain("What applying changes");
    model.edit("work");
    expect(model.snapshot().editor).not.toBe(editor);
  });

  it("can be taken back step by step", async () => {
    const model = new EditorModel(core().bridge, "work");
    await model.open();
    await model.change((draft) => withToken(draft, "space.md", "10px"));
    await model.change((draft) => withSurface(draft, "dock", GLASS));
    await model.change((draft) => draft);
    expect(model.snapshot().past).toHaveLength(2);
    await model.undo();
    expect(model.snapshot().document?.surfaces).toBeUndefined();
    await model.reset();
    expect(isChanged(model.snapshot())).toBe(false);
    await model.undo();
    expect(model.snapshot().document?.tokenOverrides).toEqual({ "space.md": "10px" });
  });

  it("cannot be applied while the core refuses it, and shows the last answer", async () => {
    const { bridge } = core();
    const problem: Problem = { code: "GLINT_PROFILE_INVALID_VALUE", category: "failure", message: "not a version" };
    const good = bridge.inspectProfile;
    bridge.inspectProfile = async (profile, document) => (document?.baseTheme?.version === "x" ? { ok: false, problem } : good(profile, document));
    const model = new EditorModel(bridge, "work");
    await model.open();
    await model.change((draft) => withBase(draft, { ...MONO, version: "x" }));
    expect(model.snapshot()).toMatchObject({ problem, checking: false });
    expect(model.snapshot().shown?.document).toEqual(DOCUMENT);
    expect(applyObstacle(model.snapshot())).toBe("The core does not accept this change.");
  });
});

describe("the document", () => {
  it("is as before when a change is taken back, and keeps what the page does not know", () => {
    const place = PLACES["dock"] as SurfacePlacement;
    const changed = withVisible(
      withToken(withSurface(withPlacement(withPlacement(DOCUMENT, EVERYWHERE, "dock", place), "secondary", "dock", place), "dock", GLASS), "space.md", "10px"),
      "secondary",
      "dock",
      false,
    );
    expect(changed["wallpaper"]).toEqual(DOCUMENT["wallpaper"]);
    expect(changed.monitors?.["secondary"]?.["dock"]).toEqual({ kind: "floating", anchor: "bottom", margin: 8, width: 640, height: 64, visible: false });
    expect(isPlaced(changed, "secondary", "dock")).toBe(true);
    const back = withToken(withSurface(withoutPlacement(withoutPlacement(changed, "secondary", "dock"), EVERYWHERE, "dock"), "dock", null), "space.md", null);
    expect(back).toEqual(DOCUMENT);
    expect(sameDocument(back, DOCUMENT)).toBe(true);
    // Moving a surface leaves on which monitors it is.
    const everywhere = withPlacement(withTarget(DOCUMENT, "dock", "all"), EVERYWHERE, "dock", place);
    expect(everywhere.layout?.["dock"]).toMatchObject({ monitor: "all", anchor: "bottom" });
    expect(withVisible(withVisible(DOCUMENT, "primary", "dock", false), "primary", "dock", true)).toEqual(DOCUMENT);
  });
});

describe("the inspector", () => {
  const mixed = inspect(withSurface(DOCUMENT, "dock", GLASS));

  it("shows where every surface comes from, in the order that decides", () => {
    expect(stepsOf("dock", mixed)).toEqual([
      { title: "Your choice for this surface", theme: "dev.example.glass 1.1.0", has: true, wins: true },
      { title: "The profile's theme", theme: "dev.example.mono 1.0.0", has: true, wins: false },
      { title: "The theme that comes with Glint", theme: "official.default 0.3.0", has: false, wins: false },
    ]);
    expect(fallbackText("dock", mixed)).toBe("If that theme cannot be used, dev.example.mono 1.0.0 takes over.");
    expect(fallbackText("launcher", mixed)).toBe("No fallback: if that theme cannot be used, this surface is not shown.");
    const html = render(editing(withSurface(DOCUMENT, "dock", GLASS)));
    expect(html).toContain("From dev.example.glass 1.1.0. Your choice for this surface.");
    expect(html).toContain("From official.default 0.3.0. The theme that comes with Glint.");
    expect(html).toContain("No fallback: if that theme cannot be used, this surface is not shown.");
    // The exact releases, to the digest.
    expect(html).toContain("b".repeat(64));
    expect(html).toContain("dev.example.mono 1.0.0");
  });

  it("says when a surface fell back or cannot be shown", () => {
    const broken = structuredClone(mixed);
    const dock = broken.plan.surfaces["dock"] as PlannedSurface;
    dock.fallback = { requested: "surface-override", theme: "dev.example.glass@1.1.0", reason: "missing", to: "base-theme" };
    dock.layer = "base-theme";
    expect(fallbackText("dock", broken)).toBe("dev.example.glass 1.1.0 cannot supply it (it is not installed), so the profile's theme does.");
    expect(shownText("dock", broken, "windows")).toEqual({ tone: "attention", text: "Shown, from a fallback" });
    dock.status = { state: "blocked", capability: "surface.dock" };
    expect(shownText("dock", broken, "windows")).toEqual({ tone: "down", text: "Not shown. Windows does not offer Glint surface.dock." });
  });
});

describe("what applying changes", () => {
  it("is said one thing at a time", () => {
    const before = inspect(DOCUMENT);
    expect(changesOf(before, inspect(DOCUMENT))).toEqual([]);
    let document = withToken(withSurface(DOCUMENT, "dock", GLASS), "accent.default", "#dddddd");
    document = withPlacement(document, EVERYWHERE, "panel", { kind: "edge", anchor: "bottom", monitor: "all", height: 48, margin: 0 });
    document = withVisible(document, "secondary", "panel", false);
    expect(changesOf(before, inspect(document))).toEqual([
      "Dock comes from dev.example.glass 1.1.0 instead of dev.example.mono 1.0.0.",
      "Panel: along an edge, bottom, 48 high, at the edge. Before: along an edge, top, 36 high, at the edge.",
      "Panel on the second monitor: not shown.",
      "accent.default is #dddddd instead of #c4c7cd.",
      "The profile is locked to exactly dev.example.glass 1.1.0.",
    ]);
    const html = render(editing(document));
    expect(html).toContain("5 changes.");
    expect(html).toContain("Your desktop changes when you apply, all of it or nothing.");
    expect(html).not.toMatch(/<button[^>]*disabled=""[^>]*>Apply<\/button>/);
    expect(render(editing(DOCUMENT))).toContain("Nothing is changed yet.");
  });

  it("shows a colour that is refused next to where it was typed", () => {
    const document = withToken(DOCUMENT, "accent.default", "#101010");
    expect(findingsAt(inspect(document).plan.diagnostics, "/tokenOverrides/accent.default")).toHaveLength(1);
    const html = render(editing(document));
    expect(html).toContain("Text would be too hard to read with it, so the theme");
    expect(html).toContain('value="#101010"');
    expect(html).toContain(": #c4c7cd");
    // A list of fonts wraps; a cut-off value could not be checked.
    expect(html).toMatch(/<textarea[^<]*system-ui, sans-serif/);
    expect(tokenGroups(["accent.default", "accent.subtle", "space.md"])).toEqual([
      ["accent", ["accent.default", "accent.subtle"]],
      ["space", ["space.md"]],
    ]);
  });
});

describe("the questions", () => {
  it("offer one version of every theme", () => {
    const shown = inspect(withSurface(DOCUMENT, "dock", GLASS));
    const ask = baseAsk(shown, LENDERS, async () => {});
    expect(ask.choices?.map(({ text }) => text)).toEqual(["The theme that comes with Glint", "Glass 1.1.0 (dev.example.glass)"]);
    expect(ask.description).toContain("a profile takes one version of each");
  });

  it("ask before a draft is lost", () => {
    const model = new EditorModel(core().bridge, "work", editing(DOCUMENT));
    let left = false;
    const ask = editorAsk({ kind: "leave" }, model.snapshot(), model, LENDERS, () => {
      left = true;
    });
    expect(ask?.title).toBe("Leave without applying?");
    void ask?.answers[0]?.act();
    expect(left).toBe(true);
  });
});

describe("the places", () => {
  const PANEL = PLACES["panel"] as SurfacePlacement;

  it("name every surface, its place and the keys", () => {
    const html = render(editing(DOCUMENT, { selected: "launcher" }));
    // A launcher is not on the screen at first, so it is there only while it is chosen.
    for (const [id, name] of [["panel", "Panel"], ["dock", "Dock"], ["launcher", "Launcher"]] as const) {
      expect(html).toContain(`aria-label="${name}: ${placementText(PLACES[id] as SurfacePlacement)}"`);
    }
    expect(html).toContain("arrows move it, Shift and arrows resize it");
    expect(html).toContain('aria-label="Place of Launcher"');
    expect(html).toContain('aria-label="Launcher: wider"');
    expect(render(editing(DOCUMENT))).not.toContain('aria-label="Launcher: ');
  });

  it("differ per monitor, which does not make up a place for a surface that is not there", () => {
    const document = withPlacement(DOCUMENT, "secondary", "dock", { kind: "floating", anchor: "left", monitor: "primary", width: 64, height: 640, margin: 8 });
    const html = render(editing(document, { scope: "secondary", selected: "dock" }));
    expect(html).toContain("Dock: Among the windows, left, 64 wide, 640 high, 8 from the edge");
    expect(html).toContain("shows a surface at its place for every monitor");
    expect(html).toContain("Show Dock on this monitor");
    expect(render(editing(DOCUMENT, { scope: "secondary" }))).toContain("On the main monitor only: Dock.");
  });

  it("answer to the keys that the help names", () => {
    const [display] = displaysOf(null);
    if (display === undefined) throw new Error("no display");
    expect(pressed("ArrowDown", false, PANEL, display)).toMatchObject({ anchor: "bottom", height: 36 });
    expect(pressed("ArrowDown", true, PANEL, display)).toMatchObject({ anchor: "top", height: 40 });
    expect(pressed("+", false, PANEL, display)).toMatchObject({ margin: 8 });
    expect(pressed("-", false, PANEL, display)).toMatchObject({ margin: 0 });
    expect(pressed("a", false, PANEL, display)).toBeNull();
    // It is at the top already, so this is no change of the draft.
    expect(samePlace(pressed("ArrowUp", false, PANEL, display) ?? PANEL, PANEL)).toBe(true);
    expect(samePlace(pressed("ArrowDown", false, PANEL, display) ?? PANEL, PANEL)).toBe(false);
  });
});
