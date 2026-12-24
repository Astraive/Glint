// What is worth a message. Glint sees the battery and the connection; it does
// not see, and does not replace, the notifications of the system or of apps.

import type { State } from "../shared/signs.tsx";

export interface Notice {
  /** One message per source; a newer one takes the place of the older. */
  readonly source: "battery" | "network";
  readonly state: State;
  readonly title: string;
  readonly text: string;
}

export interface BatteryValue {
  readonly percent: number;
  readonly charging: boolean;
}

const LOW = 20;
const EMPTY = 10;

function need({ percent, charging }: BatteryValue): 0 | 1 | 2 {
  if (charging || percent > LOW) return 0;
  return percent > EMPTY ? 1 : 2;
}

const full = ({ percent, charging }: BatteryValue) => charging && percent === 100;

export function batteryNotice(before: BatteryValue, now: BatteryValue): Notice | null {
  const source = "battery";
  if (need(now) > need(before)) {
    return need(now) === 2
      ? { source, state: "danger", title: "Battery almost empty", text: `${now.percent} % left. Plug in now.` }
      : { source, state: "warning", title: "Battery low", text: `${now.percent} % left.` };
  }
  if (full(now) && !full(before)) {
    return { source, state: "success", title: "Battery full", text: "You can unplug the charger." };
  }
  if (now.charging && !before.charging) {
    return { source, state: "info", title: "Charging", text: `${now.percent} %` };
  }
  return null;
}

export function networkNotice(before: boolean, now: boolean): Notice | null {
  if (before === now) return null;
  return now
    ? { source: "network", state: "success", title: "Online again", text: "The connection is back." }
    : { source: "network", state: "warning", title: "Offline", text: "The connection is gone." };
}
