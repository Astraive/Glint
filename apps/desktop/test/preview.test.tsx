// The Preview page (MGR-003): mock data on a simulated desktop, one request at
// a time to the preview, and ways back that are always there. The preview
// itself is tested in crates/glint-preview, its window in e2e/window.mjs.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { Bridge, PreviewState } from "../src/ipc.ts";
import { PreviewModel } from "../src/preview/model.ts";
import { PreviewView, previewAsk } from "../src/preview/PreviewPage.tsx";
import { BUNDLED, fakeBridge, INVALID, MIDNIGHT, themeOf } from "./fake-bridge.ts";

const OLD = themeOf(MIDNIGHT);
const NEW = themeOf({ ...MIDNIGHT, version: "2.0.0", digest: "b".repeat(64) });

function preview(titles: string[], change: Partial<PreviewState> = {}): PreviewState {
  return {
    disclaimer: "This is a simulation. It does not certify anything.",
    platform: "windows",
    platforms: [
      { id: "windows", name: "Windows" },
      { id: "macos", name: "macOS" },
    ],
    desktops: titles.map((title) => ({
      title,
      safeMode: false,
      frames: [
        { surface: "panel", shown: true },
        { surface: "launcher", shown: false },
      ],
      disabled: [{ surface: "workspace-switcher", reason: "needs desktop.workspaces.read: no public way" }],
      warnings: ["the theme uses desktop.workspaces.read, which is missing here: no public way"],
    })),
    refused: [{ what: "system.audio.setVolume", reason: "simulated", count: 2 }],
    notes: [],
    ...change,
  };
}

/** A manager with two versions of a theme and the default one, which is in use. */
function manager() {
  const calls: string[] = [];
  let state: PreviewState | null = null;
  const activation = (safe: boolean) => async () => {
    calls.push(safe ? "safe mode" : "revert");
    return { ok: true, value: { package: safe ? BUNDLED : OLD, active: { profile_id: "default", digest: OLD.digest, revision: 2 } } } as const;
  };
  const bridge: Bridge = fakeBridge({
    themes: async () => ({ ok: true, value: { packages: [OLD, NEW, BUNDLED], active: { profile_id: "default", digest: BUNDLED.digest, revision: 1 } } }),
    openPreview: async (themes, platform) => {
      calls.push(`open ${themes.map((digest) => digest[0]).join(" ")} on ${platform}`);
      state = preview(themes, { platform });
      return { ok: true, value: state };
    },
    previewState: async () => ({ ok: true, value: state }),
    togglePreview: async (surface) => {
      calls.push(`toggle ${surface}`);
      state = preview(["d"], { notes: ["toggled"] });
      return { ok: true, value: null };
    },
    closePreview: async () => {
      calls.push("close");
      state = null;
      return { ok: true, value: null };
    },
    revertTheme: activation(false),
    safeMode: activation(true),
  });
  return { bridge, calls, model: new PreviewModel(bridge) };
}

const markup = (model: PreviewModel) =>
  renderToStaticMarkup(<PreviewView state={model.snapshot()} model={model} onAsk={() => {}} onEnter={async () => {}} />);

/** The answer or choice with this text. */
function answer(model: PreviewModel, text: string) {
  const state = model.snapshot();
  if (state.question === null) throw new Error("no question");
  const ask = previewAsk(state.question, state, model);
  const found = [...(ask.choices ?? []), ...ask.answers].find((entry) => entry.text === text);
  if (found === undefined) throw new Error(`no answer ${text}`);
  return found.act();
}

describe("preview", () => {
  it("shows the theme in use with mock data, and says what is simulated", async () => {
    const { model, calls } = manager();
    await model.start();
    expect(calls).toEqual(["open d on windows"]);
    const html = markup(model);
    for (const text of [
      "This is a simulation. It does not certify anything.",
      "official.default 0.1.0",
      "Workspace switcher",
      "Not there on this platform: it needs desktop.workspaces.read: no public way.",
      "the theme uses desktop.workspaces.read, which is missing here",
      "Refused system.audio.setVolume: simulated, 2 times",
      'aria-label="Hide Panel"',
      'aria-label="Show Launcher"',
    ]) {
      expect(html).toContain(text);
    }
  });

  it("compares two versions and pretends to be another platform", async () => {
    const { model, calls } = manager();
    await model.start();
    model.ask("theme");
    await answer(model, "dev.example.midnight 1.2.0");
    model.ask("compare");
    await answer(model, "dev.example.midnight 2.0.0");
    model.ask("platform");
    await answer(model, "macOS");
    expect(calls.slice(1)).toEqual(["open a on windows", "open a b on windows", "open a b on macos"]);
    expect(markup(model)).toContain('data-themes="2"');
    // A theme beside itself says nothing.
    model.ask("theme");
    await answer(model, "dev.example.midnight 2.0.0");
    expect(model.snapshot()).toMatchObject({ theme: NEW.digest, other: null, question: null });
    model.ask("compare");
    const { choices } = previewAsk("compare", model.snapshot(), model);
    expect(choices?.map(({ text }) => text)).not.toContain("dev.example.midnight 2.0.0");
  });

  it("follows the preview and closes it with the page", async () => {
    const { model, calls } = manager();
    await model.start();
    await model.toggle("launcher");
    expect(model.snapshot().shown?.notes).toEqual(["toggled"]);
    await Promise.all([model.choose({ platform: "macos" }), model.close()]);
    expect(calls.slice(1)).toEqual(["toggle launcher", "open d on macos", "close"]);
  });

  it("has the ways back in every state, first on the page and never off", async () => {
    const { bridge, model, calls } = manager();
    const failing = new PreviewModel(fakeBridge({ ...bridge, openPreview: async () => ({ ok: false, problem: { ...INVALID, code: "GLINT_PREVIEW_RELEASE" } }) }));
    const down = new PreviewModel(fakeBridge({ themes: async () => ({ ok: false, problem: { code: "GLINT_IPC_UNAVAILABLE", category: "unavailable", message: "no endpoint" } }) }));
    await Promise.all([model.start(), failing.start(), down.start()]);
    expect(markup(failing)).toContain("GLINT_PREVIEW_RELEASE");
    expect(markup(down)).toContain("Daemon unavailable");
    for (const each of [new PreviewModel(bridge), model, failing, down]) {
      const buttons = markup(each).match(/<button[^>]*>[^<]*/g) ?? [];
      expect(buttons.slice(0, 2).map((button) => button.replace(/<[^>]*>/, ""))).toEqual(["Theme before", "Safe mode"]);
      for (const button of buttons.slice(0, 2)) expect(button).not.toMatch(/disabled|tabindex="-1"/i);
    }

    // Both ask first and then change the desktop, not the preview.
    model.ask("revert");
    await answer(model, "Go back");
    expect(model.snapshot().notice).toMatchObject({ kind: "done", text: "dev.example.midnight 1.2.0 is in use again in the profile default." });
    model.ask("safe-mode");
    await answer(model, "Turn on");
    expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "done", text: expect.stringContaining("Safe mode is on") } });
    expect(calls).toEqual(["open d on windows", "revert", "safe mode"]);
  });
});
