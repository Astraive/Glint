// When the backdrop moves, how sharp it is drawn and where the sculpture
// stands. Pure, so the rules that keep it cheap are unit tested.

import type { Tone } from "../status.ts";

/** Sculpture drawn for each area, by the shader's number for it. */
export const SCULPTURES: Record<string, number> = {
  home: 0,
  discover: 1,
  installed: 2,
  customize: 3,
  preview: 4,
  integrations: 5,
  developer: 6,
  settings: 7,
};

/** The slow drift stops this long after the last sign of the user. */
export const REST_AFTER_MS = 20_000;

export interface MotionInput {
  /** The user's own Motion switch. */
  enabled: boolean;
  /** The system asks for reduced motion. */
  reduced: boolean;
  visible: boolean;
  focused: boolean;
  idleMs: number;
}

/** Whether the sculpture may keep drifting. Anything else draws only on a change. */
export function mayDrift({ enabled, reduced, visible, focused, idleMs }: MotionInput): boolean {
  return enabled && !reduced && visible && focused && idleMs < REST_AFTER_MS;
}

/** Drawing scales while moving, sharpest first; after the last one the picture stands still. */
export const SCALES = [1, 0.75, 0.5] as const;

/** Never draw more pixels than this, however large the window. */
export const MAX_PIXELS = 1_600_000;

export function drawingSize(width: number, height: number, ratio: number, scale: number): [number, number] {
  let factor = Math.min(ratio, 1.5) * scale;
  const pixels = width * height * factor * factor;
  if (pixels > MAX_PIXELS) factor *= Math.sqrt(MAX_PIXELS / pixels);
  return [Math.max(1, Math.round(width * factor)), Math.max(1, Math.round(height * factor))];
}

export interface Quality {
  /** Index into SCALES. */
  level: number;
  /** False once even the smallest scale is too slow: no drift from then on. */
  smooth: boolean;
}

/** Slower than this per frame is not smooth. */
export const SLOW_FRAME_MS = 45;

/** A still picture is drawn once, so it can always be sharp. */
export function scaleOf({ level, smooth }: Quality): number {
  return smooth ? (SCALES[level] ?? 1) : 1;
}

/** Frames looked at before the scale is judged. */
export const SAMPLE = 12;

/** After this long at a reduced quality, using the window again earns a fresh try. */
export const RETRY_AFTER_MS = 300_000;

/** The typical frame. One long gap (a hidden window, sleep) does not count. */
export function typicalFrame(samples: readonly number[]): number {
  return [...samples].sort((a, b) => a - b)[Math.floor(samples.length / 2)] ?? 0;
}

export function nextQuality(quality: Quality, frameMs: number): Quality {
  if (frameMs <= SLOW_FRAME_MS || !quality.smooth) return quality;
  return quality.level < SCALES.length - 1 ? { level: quality.level + 1, smooth: true } : { ...quality, smooth: false };
}

export interface Placement {
  /** Centre in CSS pixels from the top left. */
  x: number;
  y: number;
  radius: number;
  /** 0 hides the sculpture, 1 is full strength. */
  strength: number;
}

/** Below this width (app.css has the same limit) words and sculpture share the page. */
export const NARROW = 1000;

/** Areas with words beside the sculpture instead of below it. */
const WORDS_BESIDE = new Set(["home", "discover", "installed", "customize", "preview", "integrations", "settings"]);

/** Where their words may end: app.css gives them 56% of the page beside the 220px sidebar. */
export function textEnd(width: number): number {
  return 252 + 0.56 * (width - 284);
}

/** Pages with words leave room for them; the ones to come give it the stage. */
export function placement(area: string, width: number, height: number): Placement {
  const narrow = width < NARROW;
  const beside = WORDS_BESIDE.has(area);
  const stage = beside ? { x: 0.81, y: 0.38, size: 0.29 } : { x: 0.76, y: 0.42, size: 0.34 };
  const radius = Math.min(height * stage.size, width * (narrow ? 0.17 : 0.2));
  return {
    x: narrow ? width - radius * 1.05 : Math.max(width * stage.x, beside ? textEnd(width) + radius * 1.06 : 0),
    y: height * stage.y,
    radius,
    // A small window puts words in front of it, so it steps back (the shader dims it too).
    strength: narrow ? 0.45 : 1,
  };
}

/** Home's sphere is whole while the core is well and comes apart when it is not. */
export const GAPS: Record<Tone | "pending", number> = { ok: 0.02, pending: 0.07, attention: 0.15, down: 0.36 };

/** Installed's stack lies still, and lifts apart to take in a file. */
export const LIFTED = 0.34;

/** How far the area's sculpture has come apart. */
export function gapOf(area: string, tone: Tone | "pending", receiving: boolean): number {
  if (area === "installed") return receiving ? LIFTED : 0;
  return GAPS[tone];
}

/** `#rrggbb`, or the `#rgb` a minifier makes of it, to three numbers from 0 to 1. */
export function hexToRgb(hex: string): [number, number, number] {
  const digits = hex.trim().slice(1);
  const value = Number.parseInt(digits.length === 3 ? digits.replace(/./g, "$&$&") : digits, 16);
  return [(value >> 16) / 255, ((value >> 8) & 255) / 255, (value & 255) / 255];
}

/** Move `from` towards `to`, the same whatever the frame rate. */
export function approach(from: number, to: number, ms: number, halfLifeMs: number): number {
  const next = to + (from - to) * 2 ** (-ms / halfLifeMs);
  return Math.abs(next - to) < 0.0005 ? to : next;
}
