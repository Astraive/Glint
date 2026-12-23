// The Integrations page (MGR-009): what the system offers, what the theme in
// use makes of it, its permissions, and the adapter's state.

import { CAPABILITY_IDS } from "@glint/types/capabilities";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { IntegrationsView } from "../src/integrations/IntegrationsPage.tsx";
import { features, permissionRows, stateOf, surfaceName, surfaceViews } from "../src/integrations/words.ts";
import type { DaemonStatus, ThemeSummary } from "../src/ipc.ts";
import { DOWN, NO_FEATURES, running, SYSTEM, withAdapter } from "./fake-bridge.ts";

const render = (status: DaemonStatus | null) => renderToStaticMarkup(<IntegrationsView status={status} system={{ ok: true, value: SYSTEM }} />);

function theme(): ThemeSummary {
  const { theme } = running().snapshot;
  if (theme === null) throw new Error("no theme");
  return theme;
}

describe("integrations", () => {
  it("does not claim a feature without an adapter", () => {
    const html = render(running());
    expect(html).toContain("No system features yet");
    expect(html).toContain("has no adapter for your system");
    expect(html).toContain("Your system offers none of them to Glint.");
    expect(html).toContain(`${CAPABILITY_IDS.length} features that are not offered here`);
    expect(html).not.toContain("Works here");
    // The adapter's state in the words of `glint doctor`.
    expect(html).toContain(NO_FEATURES);
  });

  it("shows what an adapter offers and in which state", () => {
    const status = withAdapter(
      [
        { id: "surface.panel", state: "supported" },
        { id: "system.brightness.write", state: "permission-required" },
        { id: "native.wallpaper.set", state: "from-a-newer-core" },
      ],
      1,
    );
    const html = render(status);
    expect(html).toContain("1 of 3 usable");
    expect(html).toContain("Works here");
    expect(html).toContain("Needs a permission from the system first");
    expect(html).toContain("Not usable (from-a-newer-core). Changes a system setting.");
    const { capabilities } = status.snapshot;
    if (capabilities === null) throw new Error("no capabilities");
    const { offered, missing } = features(capabilities);
    expect(offered.map(({ id }) => id)).toEqual(["surface.panel", "system.brightness.write", "native.wallpaper.set"]);
    expect(offered.length + missing.length).toBe(CAPABILITY_IDS.length);
  });

  it("says when discovery failed", () => {
    const html = render(
      running({ capabilities: { adapter: "windows", generation: 1, advertised: 0, usable: 0, discovery_error: "adapter-failure" } }),
    );
    expect(html).toContain("Features unknown");
    expect(html).toContain("adapter-failure");
  });

  it("knows nothing without a core", () => {
    const html = render(DOWN);
    expect(html).toContain("Daemon unavailable");
    expect(html).toContain("GLINT_IPC_UNAVAILABLE");
    expect(html).not.toContain("Adapter");
    expect(render(null)).toContain("Asking the core...");
  });

  it("explains each surface of the theme in use", () => {
    expect(surfaceViews(theme())).toEqual([
      { id: "dock", name: "Dock", tone: "down", text: "Not shown. Not offered here." },
      { id: "panel", name: "Panel", tone: "down", text: "Not shown. Not offered here." },
    ]);
    const fallback = { from: "dev.example.glass@1.0.0", reason: "missing", to: "official.default@0.1.0" };
    const mixed: ThemeSummary = {
      ...theme(),
      surfaces: ["panel"],
      skipped: [],
      resolution: [{ surface: "panel", source: null, override: null, host: "windows", capability: "supported", permissions: [], fallback }],
    };
    expect(surfaceViews(mixed)[0]).toMatchObject({ tone: "ok", text: "Supported, in place of dev.example.glass@1.0.0 (missing)" });
    expect(surfaceName("volume-osd")).toBe("Volume OSD");
    expect(surfaceName("custom:official.default.clock")).toBe("Clock");
  });

  it("lists each permission once with who asks for it", () => {
    expect(permissionRows(theme())).toEqual([
      { id: "system.audio.read", summary: expect.any(String), granted: false, surfaces: ["Dock", "Panel"] },
    ]);
    expect(render(running())).toContain("Not granted. For: Dock, Panel.");
  });

  it("has words for every state, with a shape of its own only when it works", () => {
    for (const state of ["supported", "read-only", "experimental", "permission-required", "unsupported-platform", "unknown-capability"]) {
      expect(stateOf(state).tone === "ok").toBe(state === "supported");
    }
  });
});
