// The welcome page (MGR-011): what Glint found, the theme that is already
// there, which surfaces work and why not, in line with `glint doctor`.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App } from "../src/App.tsx";
import type { DaemonStatus, SystemReport } from "../src/ipc.ts";
import { WelcomeView } from "../src/welcome/WelcomePage.tsx";
import { monitorVital, welcomeVitals } from "../src/welcome/words.ts";
import { DOWN, fakeBridge, INVALID, NO_FEATURES, running, SYSTEM, withAdapter } from "./fake-bridge.ts";

const render = (status: DaemonStatus | null, system: SystemReport = SYSTEM) =>
  renderToStaticMarkup(<WelcomeView status={status} system={{ ok: true, value: system }} onDone={() => {}} />);

describe("welcome", () => {
  it("comes first for a new user and not again", () => {
    expect(renderToStaticMarkup(<App bridge={fakeBridge()} firstRun />)).toContain("Welcome to Glint");
    expect(renderToStaticMarkup(<App bridge={fakeBridge()} firstRun={false} />)).not.toContain("Welcome to Glint");
  });

  it("names the system, the session, the monitors and the features", () => {
    expect(welcomeVitals(running(), SYSTEM)).toEqual([
      { label: "System", value: "Windows", note: "x86_64, at this computer" },
      { label: "Monitors", value: "2", note: "2560 x 1440 at 150%, 1920 x 1080" },
      { label: "System features", value: "0 / 0", note: "usable / offered" },
    ]);
    expect(welcomeVitals(withAdapter([{ id: "surface.panel", state: "supported" }], 1), SYSTEM)[2]?.value).toBe("1 / 1");
    expect(monitorVital(null).value).toBe("Not known");
  });

  it("shows the theme that comes with Glint and why its surfaces are not shown", () => {
    const html = render(running());
    expect(html).toContain("official.default 0.1.0 is your theme");
    expect(html).toContain("It comes with Glint, so it is here without a network.");
    expect(html).toContain("Not shown. Not offered here.");
    expect(html).toContain(NO_FEATURES);
  });

  it("tells a supported surface from one that is not", () => {
    const status = running();
    const { theme } = status.snapshot;
    if (!theme?.resolution) throw new Error("no theme");
    const [dock, panel] = theme.resolution;
    if (dock === undefined || panel === undefined) throw new Error("no surfaces");
    const html = render(
      running({ theme: { ...theme, surfaces: ["panel"], skipped: ["dock"], resolution: [dock, { ...panel, capability: "supported" }] } }),
    );
    expect(html).toMatch(/Panel<\/strong><span[^>]*data-tone="ok"/);
    expect(html).toMatch(/Dock<\/strong><span[^>]*data-tone="down"/);
  });

  it("explains closing and stopping, and that no network is needed", () => {
    const html = render(running());
    expect(html).toContain("Closing this window only closes the window. Glint keeps running.");
    expect(html).toContain("your taskbar, windows and system settings stay as they are");
    expect(html).toContain("works without a network");
  });

  it("still says what it found when no core runs, and claims no theme", () => {
    const html = render(DOWN);
    expect(html).toContain("One step left");
    expect(html).toContain("Daemon unavailable");
    expect(html).toContain("Windows");
    expect(html).toContain("Not known");
    expect(html).not.toContain("is your theme");
    const unread = renderToStaticMarkup(<WelcomeView status={DOWN} system={{ ok: false, problem: INVALID }} onDone={() => {}} />);
    expect(unread).toContain(INVALID.code);
  });
});
