// Installing from an address and updating (MGR-006): what is disclosed before a
// download, that new permissions need a yes each, that a no keeps the old
// version, and the way back. The same steps run against real servers and a real
// store in src-tauri/tests/source_install.rs.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App } from "../src/App.tsx";
import { DiscoverModel } from "../src/discover/model.ts";
import { sourceAsk } from "../src/discover/source.tsx";
import { foundFacts, registryName } from "../src/discover/words.ts";
import { InstalledModel, type Question } from "../src/installed/model.ts";
import { questionTexts } from "../src/installed/QuestionDialog.tsx";
import { compatibilityChanges, surfaceText } from "../src/installed/update.ts";
import type { Bridge, InstalledTheme, Offer, Problem, SourceFound, ThemeReview, ThemeUpdate, UpdateApproval, UpdateLook } from "../src/ipc.ts";
import { PreviewModel } from "../src/preview/model.ts";
import { PreviewView } from "../src/preview/PreviewPage.tsx";
import { fakeBridge, MIDNIGHT, themeOf } from "./fake-bridge.ts";

const GIT = "https://github.com/someone/midnight.git";
const WRITE = "system.audio.write";
const PANEL = "surface.panel";
const nothing = async () => {};

const FROM: ThemeReview = {
  ...MIDNIGHT,
  origin: "git:https://github.com/someone/midnight.git",
  source_kind: "git",
  source_locator: GIT,
  permissions: MIDNIGHT.permissions.filter(({ id }) => id === PANEL),
};
const TO: ThemeReview = { ...FROM, version: "1.3.0", digest: "b".repeat(64), permissions: MIDNIGHT.permissions };
const UPDATE: ThemeUpdate = {
  from: FROM,
  to: TO,
  added: [WRITE],
  removed: [],
  kept: [PANEL],
  restored: [],
  profiles: [
    {
      id: "home",
      active: true,
      surfaces: [
        { surface: "panel", before: `${FROM.id}@1.2.0`, after: `${FROM.id}@1.3.0`, effect: "updated", moved: true },
        { surface: "dock", before: `${FROM.id}@1.2.0`, after: "official.default@0.1.0", effect: "replaced" },
      ],
    },
  ],
  applied: false,
};
const REFUSED: Problem = { code: "GLINT_DAEMON_PERMISSION_NOT_APPROVED", category: "permission-denied", message: "not approved" };

/** A core with Midnight 1.2.0 from Git in use, and its source. */
function setup(look: UpdateLook = { state: "available", offer: { id: 7, name: "theme.glint" }, update: UPDATE }, goingBack: Partial<ThemeUpdate> = {}) {
  let installed: InstalledTheme = themeOf(FROM, { profiles: ["home"] });
  const approvals: (UpdateApproval & { offer: number | null })[] = [];
  const forgotten: number[] = [];
  const back: ThemeUpdate = { ...UPDATE, from: TO, to: FROM, added: [], kept: [PANEL], removed: [WRITE], ...goingBack };
  const bridge: Bridge = fakeBridge({
    themes: async () => ({ ok: true, value: { packages: [installed], active: { profile_id: "home", digest: installed.digest, revision: 1 } } }),
    lookForUpdate: async () => ({ ok: true, value: look }),
    updateTheme: async (_digest, offer, approval) => {
      const update = offer === null ? back : UPDATE;
      if (approval === null) return { ok: true, value: update };
      approvals.push({ ...approval, offer });
      if (update.added.some((id) => !approval.permissions.includes(id))) return { ok: false, problem: REFUSED };
      installed = offer === null ? themeOf(FROM, { profiles: ["home"] }) : themeOf(TO, { profiles: ["home"], updated_from: "1.2.0" });
      return { ok: true, value: { ...update, applied: true } };
    },
    forgetFile: async (offer) => {
      forgotten.push(offer);
      return { ok: true, value: null };
    },
  });
  const model = new InstalledModel(bridge);
  return { model, bridge, approvals, forgotten, version: () => installed.version, theme: () => installed };
}

function open(model: InstalledModel): Extract<Question, { kind: "update" }> {
  const { question } = model.snapshot();
  if (question?.kind !== "update") throw new Error(`no update is open: ${question?.kind}`);
  return question;
}

const details = (question: Question) => renderToStaticMarkup(<>{questionTexts(question, { onCompare: () => {} }).details}</>);

describe("an update", () => {
  it("shows its source, the permissions, this system and the layout before anything changes", async () => {
    const { model, approvals, theme } = setup();
    await model.askUpdate(theme());
    const question = open(model);
    const { title, description, answers } = questionTexts(question);
    expect(title).toBe("Update Midnight to 1.3.0?");
    expect(description).toContain("if you say no, 1.2.0 stays in use");
    expect(answers).toEqual([{ text: "Update to 1.3.0", disabled: true }]);
    const html = details(question);
    expect(html).toContain(`External source: Git repository ${GIT}.`);
    expect(html).toContain("Change the output volume and mute state.");
    expect(html).toContain("New. Required, moderate sensitivity, changes a system setting.");
    expect(html).toContain(`Still allowed: ${PANEL}.`);
    expect(html).toContain("It works here as 1.2.0 does.");
    expect(html).toContain("In home, the profile in use:");
    expect(html).toContain("dev.example.midnight@1.2.0 becomes dev.example.midnight@1.3.0, in another place or size");
    expect(html).toContain("falls back to official.default@0.1.0, because the other version does not have it");
    expect(html).toContain("1.2.0 stays installed.");
    expect(html).toContain(">See both versions</button>");
    expect(html).toContain(TO.digest);
    expect(approvals).toEqual([]);
  });

  it("keeps the old version when the user says no", async () => {
    const { model, approvals, forgotten, version, theme } = setup();
    await model.load();
    await model.askUpdate(theme());
    model.allow(WRITE, true);
    model.dismiss();
    expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "done", text: "dev.example.midnight stays at 1.2.0. Nothing changed." } });
    expect(forgotten).toEqual([7]);
    expect(approvals).toEqual([]);
    expect(version()).toBe("1.2.0");
  });

  it("needs a yes to every new permission, and the core has the last word", async () => {
    const { model, approvals, version, theme } = setup();
    await model.askUpdate(theme());
    // Not reachable with the button, which is off; the core refuses it anyway.
    await model.confirm();
    expect(approvals).toEqual([{ digest: TO.digest, permissions: [PANEL], offer: 7 }]);
    expect(model.snapshot().notice).toMatchObject({ kind: "failed", text: "dev.example.midnight stays at 1.2.0. Nothing changed.", problem: REFUSED });
    expect(version()).toBe("1.2.0");

    await model.askUpdate(theme());
    model.allow(WRITE, true);
    expect(questionTexts(open(model)).answers).toEqual([{ text: "Update to 1.3.0", disabled: false }]);
    expect(details(open(model))).toMatch(/aria-label="Allow system\.audio\.write"[^>]*aria-pressed="true"|aria-pressed="true"[^>]*aria-label="Allow system\.audio\.write"/);
    model.allow(WRITE, false);
    expect(open(model).allowed).toEqual([]);
    model.allow(WRITE, true);
    await model.confirm();
    expect(approvals.at(-1)).toEqual({ digest: TO.digest, permissions: [PANEL, WRITE], offer: 7 });
    expect(version()).toBe("1.3.0");
    expect(model.snapshot().notice).toMatchObject({ kind: "done", text: expect.stringContaining("is 1.3.0 now. Used by home. 1.2.0 stays installed") });
  });

  it("goes back to the version before", async () => {
    const { model, approvals, version, theme } = setup();
    await model.askUpdate(theme());
    model.allow(WRITE, true);
    await model.confirm();
    const html = renderToStaticMarkup(
      <App bridge={fakeBridge()} initialArea="installed" initialInstalled={{ list: { packages: [theme()], active: null } }} />,
    );
    expect(html).toContain('aria-label="Go back from dev.example.midnight 1.3.0 to 1.2.0"');

    await model.askGoBack(theme());
    const question = open(model);
    expect(questionTexts(question)).toMatchObject({ title: "Go back to Midnight 1.2.0?", answers: [{ text: "Go back to 1.2.0", disabled: false }] });
    expect(details(question)).not.toContain("See both versions");
    expect(details(question)).toContain("Nothing that is off now comes on again.");
    await model.confirm();
    expect(approvals.at(-1)).toEqual({ digest: FROM.digest, permissions: [PANEL], offer: null });
    expect(version()).toBe("1.2.0");
  });

  it("says what comes on again on the way back, and leaves it off without a yes", async () => {
    // The newer version does not ask for it; the earlier one was allowed it.
    const older = { ...FROM, permissions: MIDNIGHT.permissions };
    const newer = { ...TO, permissions: FROM.permissions };
    for (const yes of [false, true]) {
      const { model, approvals, theme } = setup(undefined, { from: newer, to: older, removed: [], restored: [WRITE] });
      await model.askGoBack(theme());
      const question = open(model);
      const html = details(question);
      expect(html).not.toMatch(/nothing new|comes on again\./i);
      expect(html).toContain("You allowed 1.2.0 more than 1.3.0 asks for. It stays off unless you allow it again.");
      expect(html).toContain("Change the output volume and mute state.");
      expect(html).toContain("Allowed before. Required, moderate sensitivity, changes a system setting.");
      expect(html).toContain(`aria-label="Allow ${WRITE}"`);
      expect(questionTexts(question).answers).toEqual([{ text: "Go back to 1.2.0", disabled: false }]);
      if (yes) model.allow(WRITE, true);
      await model.confirm();
      expect(approvals.at(-1)?.permissions).toEqual(yes ? [PANEL, WRITE] : [PANEL]);
    }
  });

  it("tells a permission that is required now from a new one", async () => {
    const optional = MIDNIGHT.permissions.map((permission) => ({ ...permission, role: "optional" as const }));
    const update = { ...UPDATE, from: { ...FROM, permissions: optional } };
    const { model, theme } = setup({ state: "available", offer: { id: 7, name: "theme.glint" }, update });
    await model.askUpdate(theme());
    const html = details(open(model));
    expect(html).toContain("Required now. Required, moderate sensitivity");
    expect(html).not.toContain("New.");
  });

  it("waits while both versions are looked at", async () => {
    const { model, bridge, forgotten, theme } = setup();
    await model.askUpdate(theme());
    model.compare();
    expect(model.snapshot()).toMatchObject({ aside: true, question: { kind: "update" } });
    const { digest, offer } = open(model);
    const asked: unknown[] = [];
    const preview = new PreviewModel(
      {
        ...bridge,
        openPreview: async (...what) => {
          asked.push(what);
          return { ok: false, problem: REFUSED };
        },
      },
      { theme: digest, offer },
    );
    await preview.start();
    expect(asked).toEqual([[[FROM.digest], "windows", 7]]);
    const html = renderToStaticMarkup(<PreviewView state={preview.snapshot()} model={preview} onAsk={() => {}} onEnter={nothing} onReturn={() => {}} />);
    expect(html).toContain("dev.example.midnight 1.3.0, which is not installed");
    expect(html).toContain(">Back to the update</button>");
    model.resume();
    expect(model.snapshot().aside).toBe(false);
    expect(open(model).offer?.id).toBe(7);
    expect(forgotten).toEqual([]);
  });

  it("is said when there is none, and is not offered for a file", async () => {
    for (const [state, text] of [
      ["current", "The source of dev.example.midnight 1.2.0 has nothing newer."],
      ["changed", "Glint keeps what you installed"],
      ["no-source", "came from a file"],
    ] as const) {
      const { model, theme } = setup({ state });
      await model.askUpdate(theme());
      expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "done", text: expect.stringContaining(text) } });
    }
    const list = { packages: [themeOf(MIDNIGHT), themeOf(FROM, { id: "dev.example.other", digest: "c".repeat(64) })], active: null };
    const html = renderToStaticMarkup(<App bridge={fakeBridge()} initialArea="installed" initialInstalled={{ list }} />);
    expect(html).not.toContain('aria-label="Update dev.example.midnight');
    expect(html).toContain('aria-label="Update dev.example.other 1.2.0"');
  });

  it("names what works differently and cannot be made where the theme does not run", () => {
    const blocked: ThemeReview = { ...TO, platforms: ["windows"], capability_notices: [{ id: WRITE, role: "required", status: "blocking", reason: "unsupported" }] };
    expect(compatibilityChanges(FROM, blocked)).toEqual([
      `${WRITE}: This system does not offer it, so the theme cannot be used here.`,
      "Not made for Linux any more.",
    ]);
    expect(compatibilityChanges(blocked, TO)).toEqual([`${WRITE}: works here now.`, "New: it is also made for Linux."]);
    const question: Question = { kind: "update", digest: FROM.digest, offer: { id: 7, name: "x" }, update: { ...UPDATE, to: blocked }, allowed: [WRITE] };
    expect(questionTexts(question).answers).toEqual([]);
    expect(surfaceText({ surface: "panel", before: null, after: "a.b@1.0.0", effect: "added", blocked: PANEL })).toContain(`which lacks ${PANEL}`);
  });
});

describe("a theme from an address", () => {
  const FOUND: SourceFound = {
    kind: "theme",
    address: `${GIT}#main:themes/night`,
    host: "github.com",
    source_kind: "git",
    reference: "main",
    directory: "themes/night",
    id: "dev.example.midnight",
    version: "1.2.0",
    name: null,
    themes: null,
  };
  const REGISTRY: SourceFound = { ...FOUND, kind: "registry", address: "https://github.com/friend/themes.git", reference: null, directory: null, id: null, version: null, name: "Glint Library", themes: 3 };
  const actions = { onType: () => {}, onLook: nothing, onTake: nothing };

  function discover(own: Partial<Bridge>) {
    const offers: Offer[] = [];
    const model = new DiscoverModel(fakeBridge(own), (offer) => offers.push(offer));
    model.askSource();
    return { model, offers };
  }

  it("is disclosed before it is downloaded, and then reviewed", async () => {
    const calls: string[] = [];
    const { model, offers } = discover({
      lookAtSource: async (address) => {
        calls.push(`look ${address}`);
        return { ok: true, value: FOUND };
      },
      getSource: async (address) => {
        calls.push(`get ${address}`);
        return { ok: true, value: { id: 3, name: "theme.glint" } };
      },
    });
    model.typeSource({ address: GIT });
    await model.lookAtSource();
    expect(calls).toEqual([`look ${GIT}`]);
    const source = model.snapshot().source;
    if (source === null) throw new Error("the question closed");
    const ask = sourceAsk(source, actions);
    expect(ask.title).toBe("Download this theme?");
    expect(ask.description).toContain("This is an external source.");
    const html = renderToStaticMarkup(<>{ask.details}</>);
    for (const text of ["The theme dev.example.midnight 1.2.0", FOUND.address, "github.com", "The branch, tag or commit main", "themes/night"]) expect(html).toContain(text);
    expect(offers).toEqual([]);

    await model.takeSource();
    expect(calls.at(-1)).toBe(`get ${FOUND.address}`);
    expect(offers).toEqual([{ id: 3, name: FOUND.address }]);
    expect(model.snapshot().source).toBeNull();
  });

  it("is installed only after the user read what it asks for", () => {
    const question: Question = { kind: "install", offer: { id: 3, name: GIT }, review: { ...FROM, permissions: MIDNIGHT.permissions } };
    expect(questionTexts(question).answers).toEqual([{ text: "Install", disabled: true }]);
    expect(questionTexts({ ...question, read: true }).answers).toEqual([{ text: "Install", disabled: false }]);
    const html = details(question);
    expect(html).toContain(`External source: Git repository ${GIT}.`);
    expect(html).toContain("I have read what it asks for");
    // A file of the user's own needs no second look, and one from Glint's own registry is no external source.
    expect(questionTexts({ ...question, review: MIDNIGHT }).answers).toEqual([{ text: "Install" }]);
    const own = details({ ...question, offer: { id: 3, name: "Mono 1.0.0", official: true }, review: { ...FROM, source_kind: "registry" } });
    expect(own).toContain("From Glint&#x27;s own registry. Nobody has signed this package.");
    expect(own).not.toContain("External source");
  });

  it("says why an address came to nothing and lets the user try another", async () => {
    const problem: Problem = { code: "GLINT_SOURCE_URL_SCHEME", category: "failure", message: "only https addresses" };
    const { model } = discover({ lookAtSource: async () => ({ ok: false, problem }) });
    model.typeSource({ address: "http://x" });
    await model.lookAtSource();
    const { source } = model.snapshot();
    expect(source).toMatchObject({ address: "http://x", found: null, problem });
    if (source) expect(renderToStaticMarkup(<>{sourceAsk(source, actions).details}</>)).toContain("only https addresses");
  });

  it("adds a custom registry under the user's name for it, never as Glint's", async () => {
    const added: string[][] = [];
    const { model } = discover({
      lookAtSource: async () => ({ ok: true, value: REGISTRY }),
      addRegistry: async (...what) => {
        added.push(what);
        return { ok: true, value: null };
      },
    });
    await model.lookAtSource();
    const { source } = model.snapshot();
    expect(source).toMatchObject({ name: "friend", found: REGISTRY });
    if (source) expect(sourceAsk(source, actions)).toMatchObject({ title: "Add this registry?", answers: [{ text: "Add the registry", disabled: false }] });
    expect(foundFacts(REGISTRY).slice(0, 2)).toEqual([
      { label: "What", value: "A registry with 3 themes" },
      { label: "Calls itself", value: "Glint Library" },
    ]);
    model.typeSource({ name: "a-friend" });
    await model.takeSource();
    expect(added).toEqual([["a-friend", REGISTRY.address]]);
    expect(registryName("https://gitlab.com/Some_One/x.git")).toBe("some-one");
  });
});
