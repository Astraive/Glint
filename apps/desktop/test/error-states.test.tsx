// Every state that needs an explanation (MGR-010), rendered from what the core,
// its doctor or a registry says. A state must say what happened, what stays as
// it was and what to do, and must not claim anything that nobody reported.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App, type AppProps } from "../src/App.tsx";
import { questionTexts } from "../src/installed/QuestionDialog.tsx";
import { InstalledModel, type InstalledState } from "../src/installed/model.ts";
import type { CoreSnapshot, Problem, SystemReport, WarningInfo } from "../src/ipc.ts";
import { crashState, incompatibility, invalidPackageFacts, RENDERER_CRASHED, refusal } from "../src/states.ts";
import { BUNDLED, CoreStub, INVALID, MIDNIGHT, offered, running, SYSTEM, themeOf } from "./fake-bridge.ts";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const page = (props: Partial<AppProps>) => renderToStaticMarkup(<App bridge={new CoreStub({}).bridge} firstRun={false} {...props} />);

/** The one page the server renders, without the sidebar. */
const main = (html: string) => html.slice(html.indexOf("<main"));

const LIST = { packages: [BUNDLED, themeOf(MIDNIGHT)], active: { profile_id: "default", digest: BUNDLED.digest, revision: 1 } };

describe("a registry that cannot be reached", () => {
  it("shows its last list and the way in for a local file", () => {
    const problem: Problem = { code: "GLINT_REGISTRY_OFFLINE", category: "unavailable", message: "the server cannot be reached", failure: "download-failed" };
    const html = page({
      initialArea: "discover",
      initialDiscover: {
        discovered: {
          host: "windows",
          registries: [
            {
              name: "official",
              url: "https://github.com/Astraive/glint-library.git",
              default: true,
              official: true,
              title: "Fixture library",
              state: "stale",
              synced_at: 0,
              problem,
              themes: [{ id: "official.mono", name: "Mono", version: "1.0.0", platforms: ["windows"] }],
            },
          ],
        },
      },
    });
    for (const text of ["Offline", "Not reachable. 1 theme in the list", "Mono", "Choose a file", "GLINT_REGISTRY_OFFLINE"]) expect(main(html)).toContain(text);
  });
});

describe("a theme that does not fit this system", () => {
  const needs = { ...MIDNIGHT, capability_notices: [{ id: "system.audio.write", role: "required", status: "blocking", reason: "unsupported-platform" }] } as const;

  it("names the missing capability and cannot be used", () => {
    expect(incompatibility(MIDNIGHT)).toBeNull();
    const text = incompatibility({ ...needs, capability_notices: [...needs.capability_notices] });
    expect(text).toBe(
      "It cannot be used on this system. It needs system.audio.write (Change the output volume and mute state), which Windows does not offer Glint here. The theme in use stays.",
    );
    const use = questionTexts({ kind: "use", review: { ...needs, capability_notices: [...needs.capability_notices] } });
    expect(use.title).toBe("Midnight cannot be used here");
    expect(use.answers).toEqual([]);
    expect(renderToStaticMarkup(<>{use.details}</>)).toContain("It needs system.audio.write");
    // An optional one that is missing is no obstacle.
    expect(incompatibility({ ...MIDNIGHT, capability_notices: [{ id: "surface.panel", role: "optional", status: "disabled", reason: "x" }] })).toBeNull();
  });
});

describe("a theme whose page crashes", () => {
  const crash = (message: string): WarningInfo => ({ stage: "start-shell", code: RENDERER_CRASHED, message, surface: "panel" });
  const theme = running().snapshot.theme as NonNullable<CoreSnapshot["theme"]>;

  it("says that the rest stays while the core opens it again", () => {
    const status = running({ warnings: [crash("panel crashed (1 times); it opens again in 1000 ms")] });
    const html = main(page({ initialStatus: status }));
    expect(html).toContain("A part of the theme crashed");
    expect(html).toContain("Panel crashed (1 times); it opens again in 1000 ms.");
    expect(html).toContain("The rest of the theme stays.");
    expect(html).toContain(">Save a report</button>");
    expect(html).not.toContain("Your profile is unchanged");
  });

  it("says that the default theme is shown once the core gave up on it", () => {
    const status = running({ warnings: [crash("panel crashed (5 times); safe mode is on")], theme: { ...theme, origin: "installed", profile_id: "safe-mode", version: "0.3.0" } });
    const html = main(page({ initialStatus: status }));
    expect(html).toContain("A theme crashed, and safe mode is on");
    expect(html).not.toContain("The rest of the theme stays");
    expect(html).toContain("Glint shows official.default 0.3.0 now, which comes with Glint.");
    expect(html).toContain("Your profile is unchanged.");
    expect(html).toContain(RENDERER_CRASHED);
  });

  it("is not claimed for other warnings or safe mode alone", () => {
    expect(crashState({ warnings: [{ stage: "start-shell", code: "GLINT_CORE_WARN_SURFACE", message: "x" }], theme })).toBeNull();
    expect(crashState({ warnings: [], theme: { ...theme, profile_id: "safe-mode" } })).toBeNull();
  });
});

describe("a core that refuses this window", () => {
  const denied: Problem = { code: "GLINT_IPC_PERMISSION_DENIED", category: "permission-denied", message: "the endpoint belongs to another user" };

  it("turns the controls off and says why, for everyone", () => {
    const html = main(page({ initialArea: "installed", initialInstalled: { list: LIST, problem: denied } }));
    const why = /<p class="aside" id="([^"]+)">Changes are off here: the core belongs to another user or session/.exec(html)?.[1];
    expect(why).toBeDefined();
    const buttons = [...html.matchAll(/<button[^>]*aria-label="(?:Use|Pin|Export|Remove) [^>]*>/g)].map(([tag]) => tag);
    expect(buttons).toHaveLength(8);
    for (const button of buttons) {
      expect(button).toMatch(/disabled=""|aria-disabled="true"/);
      expect(button).toContain(`aria-describedby="${why}"`);
    }
    expect(refusal({ ...denied, category: "unavailable" })).toBeNull();
    expect(refusal(null)).toBeNull();
  });

  it("does the same for what Discover would install", () => {
    const registry = {
      name: "official",
      url: "https://github.com/Astraive/glint-library.git",
      default: true,
      official: true,
      title: "Fixture library",
      state: "updated",
      synced_at: 0,
      problem: null,
      themes: [{ id: "official.mono", name: "Mono", version: "1.0.0", platforms: ["windows"] }],
    } as const;
    const discovered = { host: "windows", registries: [{ ...registry, themes: registry.themes.map((theme) => ({ ...theme, platforms: [...theme.platforms] })) }] };
    const get = (html: string) => /<button[^>]*aria-label="Get Mono 1.0.0"[^>]*>/.exec(html)?.[0] ?? "";
    const html = main(page({ initialArea: "discover", initialDiscover: { discovered, core: denied } }));
    const why = /<p class="aside" id="([^"]+)">Changes are off here: the core belongs to another user or session/.exec(html)?.[1];
    expect(why).toBeDefined();
    expect(get(html)).toMatch(/disabled=""|aria-disabled="true"/);
    expect(get(html)).toContain(`aria-describedby="${why}"`);
    expect(html).toMatch(new RegExp(`<button[^>]*aria-describedby="${why}"[^>]*>Choose a file`));
    const open = main(page({ initialArea: "discover", initialDiscover: { discovered } }));
    expect(open).not.toContain("Changes are off here");
    expect(get(open)).not.toMatch(/disabled=""|aria-disabled="true"/);
  });

  it("leaves them on when it answers", () => {
    const html = main(page({ initialArea: "installed", initialInstalled: { list: LIST } }));
    expect(html).not.toContain("Changes are off here");
    expect(html).not.toMatch(/<button[^>]*aria-label="Pin [^>]*disabled=""/);
  });
});

describe("an invalid package", () => {
  async function after(system: SystemReport): Promise<InstalledState> {
    const core = new CoreStub({ 0: INVALID });
    core.bridge.systemReport = async () => ({ ok: true, value: system });
    const model = new InstalledModel(core.bridge);
    await model.load();
    model.onFiles(offered("broken.glint"));
    await settle();
    expect(core.calls).toEqual([]);
    return model.snapshot();
  }

  it("says that the theme before stays, that nothing is left, and offers a report", async () => {
    const state = await after(SYSTEM);
    expect(state.notice).toMatchObject({ kind: "failed", problem: INVALID, facts: ["official.default 0.1.0 is still in use.", "Nothing of the file was kept."] });
    const html = main(page({ initialArea: "installed", initialInstalled: state }));
    expect(html).toContain("broken.glint was not installed. Nothing changed.");
    expect(html).toContain("official.default 0.1.0 is still in use. Nothing of the file was kept.");
    expect(html).toContain("GLINT_PACKAGE_NOT_A_ZIP");
    expect(html).toContain(">Save a report</button>");
  });

  it("does not say that nothing is left when something is or nobody knows", () => {
    const with_ = (installer: SystemReport["report"]["installer"]) => ({ ...SYSTEM, report: { ...SYSTEM.report, installer } });
    expect(invalidPackageFacts(null, with_({ pendingInstalls: 0, pendingApplies: 0, stagingEntries: 2, trashEntries: 0 }))).toEqual([
      "2 leftovers of an installation will be removed when Glint starts again.",
    ]);
    expect(invalidPackageFacts(null, with_(null))).toEqual([]);
    expect(invalidPackageFacts(null, null)).toEqual([]);
  });

  it("saves the redacted report where the user finds it", async () => {
    const core = new CoreStub({});
    core.bridge.saveReport = async () => ({ ok: true, value: { path: "C:\\Downloads\\glint-diagnostics.json" } });
    const model = new InstalledModel(core.bridge);
    await model.saveReport();
    expect(model.snapshot().notice).toEqual({ kind: "done", text: "Saved to C:\\Downloads\\glint-diagnostics.json. Look through it before you share it." });
  });
});
