// The Settings page (MGR-009): nothing is collected or sent unless the user
// asks, what this version does not act on yet says so, and every button does
// what it says or says why not.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { DaemonStatus, Result, SystemReport } from "../src/ipc.ts";
import { SettingsModel } from "../src/settings/model.ts";
import { QUESTIONS, SettingsView } from "../src/settings/SettingsPage.tsx";
import { cacheRows, hasInterruptedChange, leadText, refreshText, sourceViews } from "../src/settings/words.ts";
import { DOWN, fakeBridge, INVALID, running, SYSTEM } from "./fake-bridge.ts";

function render(status: DaemonStatus | null, system: Result<SystemReport> | null = { ok: true, value: SYSTEM }): string {
  return renderToStaticMarkup(
    <SettingsView status={status} system={system} model={new SettingsModel(fakeBridge())} onAsk={() => {}} onWelcome={() => {}} />,
  );
}

/** The button with this text, as markup. */
function button(html: string, text: string): string {
  const found = html.match(new RegExp(`<button[^>]*>${text}</button>`));
  if (found === null) throw new Error(`no button ${text}`);
  return found[0];
}

describe("settings defaults", () => {
  it("has telemetry and diagnostics off until the user asks", () => {
    const saveReport = vi.fn();
    const model = new SettingsModel(fakeBridge({ saveReport }));
    const html = renderToStaticMarkup(
      <SettingsView status={running()} system={{ ok: true, value: SYSTEM }} model={model} onAsk={() => {}} onWelcome={() => {}} />,
    );
    expect(html).toContain("None. Glint has no telemetry and sends nothing.");
    expect(html).toContain("Off until you save one.");
    expect(saveReport).not.toHaveBeenCalled();
    expect(model.snapshot()).toEqual({ question: null, notice: null });
  });

  it("shows exactly the redacted report that a saved one holds", () => {
    const html = render(running());
    expect(html).toContain("What a report says");
    expect(html).toContain("&quot;redacted&quot;: true");
  });

  it("covers startup, sources, cache, recovery and debug", () => {
    const html = render(running());
    for (const text of [
      "running (process 4242)",
      "when you sign in",
      "Glint does not start by itself yet.",
      "The one Glint would ask first, branch main, a placeholder: it has no real address yet",
      "by itself, every 1 day",
      "reads no source yet",
      "empty",
      "schema 7, quick_check ok",
      "no interrupted install, removal or apply",
      "the defaults; you have no config.toml",
      "2 refused, 0 timed out",
    ]) {
      expect(html).toContain(text);
    }
  });

  it("claims nothing about a core that does not answer", () => {
    const html = render(DOWN);
    expect(html).toContain("not running");
    expect(html).toContain("Not known: daemon unavailable.");
    expect(html).not.toContain("when you sign in");
    expect(html).not.toContain("glint-library.invalid");
    for (const text of ["Stop Glint", "Safe mode", "Undo interrupted change"]) expect(button(html, text)).toContain("disabled");
  });

  it("says why the computer could not be read", () => {
    const html = render(running(), { ok: false, problem: INVALID });
    expect(html).toContain(`Not known: ${INVALID.message} (${INVALID.code}).`);
  });

  it("offers to undo a change only when one was interrupted", () => {
    expect(button(render(running()), "Undo interrupted change")).toContain("disabled");
    const { report } = SYSTEM;
    if (report.installer === null) throw new Error("no installer state");
    const cut = { ...SYSTEM, report: { ...report, installer: { ...report.installer, pendingApplies: 1 } } };
    expect(hasInterruptedChange(cut.report)).toBe(true);
    expect(button(render(running(), { ok: true, value: cut }), "Undo interrupted change")).not.toContain("disabled");
  });

  it("words sources and sizes as they are", () => {
    const settings = { startup: "manual", auto_sync: false, cache_ttl_seconds: 5400, sources: [{ name: "friends", url: "https://x.example/t.git", default: false }] };
    expect(sourceViews(settings)).toEqual([{ name: "friends", url: "https://x.example/t.git", about: "Added in your configuration" }]);
    expect(refreshText(settings)).toBe("only when you ask");
    expect(refreshText({ ...settings, auto_sync: true })).toBe("by itself, every 90 minutes");
    expect(cacheRows({ ...SYSTEM, cache: { files: 1, bytes: 2048 } })[0]?.value).toBe("2 KB in 1 file");
    expect(cacheRows({ ...SYSTEM, cache: null })[0]?.value).toBe("cannot be read");
  });
});

describe("settings actions", () => {
  it("does nothing before the answer, and then only that", async () => {
    const stopCore = vi.fn(async () => ({ ok: true, value: true }) as const);
    const model = new SettingsModel(fakeBridge({ stopCore }));
    model.ask("stop");
    expect(stopCore).not.toHaveBeenCalled();
    expect(QUESTIONS.stop.description).toContain("Your taskbar, windows and system settings stay as they are");
    model.dismiss();
    await model.confirm();
    expect(stopCore).not.toHaveBeenCalled();
    model.ask("stop");
    await model.confirm();
    expect(stopCore).toHaveBeenCalledOnce();
    expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "done" } });
  });

  it("says why safe mode, a recovery or a report failed", async () => {
    const failed = async () => ({ ok: false, problem: INVALID }) as const;
    const model = new SettingsModel(fakeBridge({ safeMode: failed, recover: failed, saveReport: failed }));
    for (const question of ["safe-mode", "recover"] as const) {
      model.ask(question);
      await model.confirm();
      expect(model.snapshot()).toMatchObject({ question: null, notice: { kind: "failed", problem: INVALID } });
    }
    await model.saveReport();
    expect(model.snapshot().notice).toMatchObject({ kind: "failed", text: "The report was not saved." });
  });

  it("says that a part was put back only when the core tried", async () => {
    for (const [failure, text] of [
      ["rollback-incomplete", "Not everything could be put back."],
      [undefined, "The interrupted change was not undone."],
    ] as const) {
      const model = new SettingsModel(fakeBridge({ recover: async () => ({ ok: false, problem: { ...INVALID, failure } }) }));
      model.ask("recover");
      await model.confirm();
      expect(model.snapshot().notice).toMatchObject({ kind: "failed", text });
    }
  });

  it("calls the settings in effect only when it knows them", () => {
    expect(leadText(running())).toContain("in effect now.");
    for (const status of [null, DOWN]) expect(leadText(status)).not.toContain("These settings are in effect now.");
  });

  it("names what a recovery put back", async () => {
    const recover = async () => ({ ok: true as const, value: { recovered: true, restored: ["test/wallpaper"] } });
    const model = new SettingsModel(fakeBridge({ recover }));
    model.ask("recover");
    await model.confirm();
    expect(model.snapshot().notice).toEqual({ kind: "done", text: "The interrupted change is undone. Put back: test/wallpaper." });
  });
});
