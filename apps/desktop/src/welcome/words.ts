// The words of the first page a new user sees (MGR-011). Pure, so that the
// summary is tested to say what `glint doctor` says.

import type { DaemonStatus, DoctorReport, Monitor, SystemReport } from "../ipc.ts";
import { platformName } from "../installed/words.ts";
import { checkText } from "../integrations/words.ts";
import type { Vital } from "../status.ts";

const SESSIONS: Record<string, string> = {
  console: "at this computer",
  "remote-desktop": "over remote desktop",
  wayland: "Wayland session",
  x11: "X11 session",
  tty: "text console",
  aqua: "macOS session",
};

export function systemVital({ system }: DoctorReport): Vital {
  const session = SESSIONS[system.session] ?? "session not recognised";
  return { label: "System", value: platformName(system.os), note: `${system.arch}, ${session}` };
}

export function monitorVital(monitors: Monitor[] | null): Vital {
  const label = "Monitors";
  if (monitors === null || monitors.length === 0) return { label, value: "Not known", note: "the system did not say" };
  const sizes = [...monitors]
    .sort((a, b) => Number(b.primary) - Number(a.primary))
    .map(({ width, height, scale }) => `${width} x ${height}${scale === 1 ? "" : ` at ${Math.round(scale * 100)}%`}`);
  return { label, value: String(monitors.length), note: sizes.join(", ") };
}

/** The same numbers `glint doctor` prints, from the same snapshot. */
export function featureVital(status: DaemonStatus): Vital {
  const label = "System features";
  const capabilities = status.state === "connected" ? status.snapshot.capabilities : null;
  if (capabilities === null) return { label, value: "Not known", note: "the core has not said" };
  return { label, value: `${capabilities.usable} / ${capabilities.advertised}`, note: "usable / offered" };
}

export function welcomeVitals(status: DaemonStatus, system: SystemReport): Vital[] {
  return [systemVital(system.report), monitorVital(system.monitors), featureVital(status)];
}

/** What `glint doctor` says about the features, word for word. */
export function doctorText(report: DoctorReport): string | null {
  return checkText(report, "capabilities");
}

/** What happens to the desktop when Glint is closed or stopped. */
export const GOOD_TO_KNOW: readonly string[] = [
  "Closing this window only closes the window. Glint keeps running.",
  "You can stop Glint in Settings. Its own surfaces close; your taskbar, windows and system settings stay as they are.",
  "All of this works without a network. Glint sends nothing and collects no usage data.",
];
