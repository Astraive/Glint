// The Installed page (MGR-002): what it shows for each theme, and that a file
// is reviewed before it is installed, appears in the list afterwards, and
// changes nothing when it is invalid. The same steps run against a real core
// in the running window in e2e/window.mjs.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App } from "../src/App.tsx";
import { InstalledModel } from "../src/installed/model.ts";
import { originText, removalOf, usageOf } from "../src/installed/words.ts";
import { BUNDLED, CoreStub, fakeBridge, INVALID, MIDNIGHT, offered, themeOf } from "./fake-bridge.ts";

/** Let every answer that is on its way arrive. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("a dropped file", () => {
  it("is reviewed, installed on the user's word and then in the list", async () => {
    const core = new CoreStub({ 0: MIDNIGHT });
    const model = new InstalledModel(core.bridge);
    await model.load();
    model.onFiles({ kind: "over" });
    expect(model.snapshot().dragging).toBe(true);
    model.onFiles(offered("midnight.glint"));
    expect(model.snapshot()).toMatchObject({ dragging: false, reading: "midnight.glint" });
    await settle();
    expect(model.snapshot().question).toMatchObject({ kind: "install", review: MIDNIGHT });
    expect(core.calls).toEqual([]);

    await model.confirm();
    expect(core.calls).toEqual(["import 0 aaaa"]);
    const { list, question, notice } = model.snapshot();
    expect(question).toBeNull();
    expect(notice).toEqual({ kind: "done", text: "Midnight 1.2.0 is installed. It is not in use until you choose it." });
    expect(list?.packages.map((theme) => theme.id)).toEqual([BUNDLED.id, MIDNIGHT.id]);
    expect(list?.active?.digest).toBe(BUNDLED.digest);
  });

  it("shows why an invalid one was refused and keeps the state", async () => {
    const core = new CoreStub({ 0: INVALID });
    const model = new InstalledModel(core.bridge);
    await model.load();
    const before = model.snapshot().list;
    model.onFiles(offered("broken.glint"));
    await settle();
    const { list, question, notice } = model.snapshot();
    expect(question).toBeNull();
    expect(notice).toMatchObject({ kind: "failed", text: "broken.glint was not installed. Nothing changed.", problem: INVALID });
    expect(list).toBe(before);
    expect(core.calls).toEqual([]);
  });

  it("is not installed when the user says no, and the next one gets its turn", async () => {
    const core = new CoreStub({ 0: MIDNIGHT, 1: INVALID, 2: { ...MIDNIGHT, name: "Third" } });
    const model = new InstalledModel(core.bridge);
    model.onFiles(offered("first.glint", "broken.glint", "third.glint"));
    await settle();
    expect(model.snapshot().question).toMatchObject({ review: { name: "Midnight" } });
    model.dismiss();
    await settle();
    expect(model.snapshot().question).toMatchObject({ review: { name: "Third" } });
    expect(core.calls).toEqual([]);
  });
});

describe("the list", () => {
  it("removes a theme that profiles use only with the default theme in its place", async () => {
    const core = new CoreStub({});
    core.packages.push(themeOf(MIDNIGHT, { profiles: ["work"] }));
    const model = new InstalledModel(core.bridge);
    await model.load();
    const theme = model.snapshot().list?.packages[1];
    if (theme === undefined) throw new Error("no theme");
    model.askRemove(theme);
    await model.confirm();
    expect(model.snapshot().notice).toMatchObject({ kind: "failed", problem: { code: "GLINT_INSTALL_IN_USE" } });
    expect(model.snapshot().list?.packages).toHaveLength(2);
    model.askRemove(theme);
    await model.confirm(true);
    expect(core.calls).toEqual(["remove aaaa false", "remove aaaa true"]);
    expect(model.snapshot().notice).toMatchObject({ kind: "done", text: expect.stringContaining("work: on the default theme now.") });
    expect(model.snapshot().list?.packages).toHaveLength(1);
  });

  it("pins, exports and says so", async () => {
    const core = new CoreStub({});
    const theme = themeOf(MIDNIGHT);
    core.packages.push(theme);
    const model = new InstalledModel(core.bridge);
    await model.pin(theme, true);
    expect(model.snapshot().list?.packages[1]?.pinned).toBe(true);
    await model.exportTheme(theme);
    expect(model.snapshot().notice).toEqual({ kind: "done", text: "Exported to C:\\Users\\someone\\Downloads\\out.glint" });
  });

  it("keeps the last list when the core stops answering", async () => {
    let up = true;
    const core = new CoreStub({});
    const model = new InstalledModel(
      fakeBridge({ themes: () => (up ? core.bridge.themes() : Promise.resolve({ ok: false, problem: INVALID } as const)) }),
    );
    await model.load();
    up = false;
    await model.load();
    expect(model.snapshot().list?.packages).toHaveLength(1);
    expect(model.snapshot().problem).toEqual(INVALID);
  });

  it("shows origin, version, use and every action with a name of its own", () => {
    const html = renderToStaticMarkup(
      <App
        bridge={fakeBridge()}
        initialArea="installed"
        initialInstalled={{
          list: {
            packages: [BUNDLED, themeOf(MIDNIGHT, { pinned: true, profiles: ["work"] })],
            active: { profile_id: "default", digest: BUNDLED.digest, revision: 3 },
          },
        }}
      />,
    );
    for (const text of [
      "2 themes",
      "Choose a file",
      "Comes with Glint",
      "In use",
      "dev.example.midnight",
      "1.2.0, Local file midnight.glint",
      "Used by work",
    ]) {
      expect(html).toContain(text);
    }
    expect(html).not.toContain("someone");
    for (const action of ["Use", "Pin", "Export", "Remove"]) {
      expect(html).toContain(`aria-label="${action} dev.example.midnight 1.2.0"`);
    }
    expect(html).toMatch(/<button[^>]*aria-pressed="true"[^>]*>Pinned</);
  });

  it("says where a theme came from and who uses it", () => {
    expect(originText(BUNDLED)).toBe("Comes with Glint");
    expect(originText({ origin: "local", source_kind: "local-directory", source_locator: "/home/x/themes/mono/" })).toBe("Local folder mono");
    expect(originText({ origin: "git:https://example.org/t", source_kind: "git", source_locator: "x" })).toBe("git:https://example.org/t");
    expect(usageOf(themeOf(MIDNIGHT), undefined).text).toBe("Not in use");
    expect(removalOf(themeOf(MIDNIGHT)).kind).toBe("free");
    expect(removalOf(BUNDLED).kind).toBe("default");
    expect(removalOf(themeOf(MIDNIGHT, { pinned: true, profiles: ["work"] })).kind).toBe("pinned");
  });
});
