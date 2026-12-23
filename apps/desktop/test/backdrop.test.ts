// The rules that keep the backdrop cheap, readable and in step with the
// areas. How it looks is checked by eye in the real window.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  approach,
  drawingSize,
  GAPS,
  hexToRgb,
  gapOf,
  LIFTED,
  MAX_PIXELS,
  mayDrift,
  type MotionInput,
  nextQuality,
  placement,
  type Quality,
  REST_AFTER_MS,
  SCALES,
  SCULPTURES,
  SAMPLE,
  scaleOf,
  SLOW_FRAME_MS,
  textEnd,
  typicalFrame,
} from "../src/backdrop/motion.ts";
import { AREAS } from "../src/pages.ts";

const inUse: MotionInput = { enabled: true, reduced: false, visible: true, focused: true, idleMs: 0 };

describe("motion rules", () => {
  it("drifts only while the window is in use and motion is wanted", () => {
    expect(mayDrift(inUse)).toBe(true);
    for (const change of [
      { enabled: false },
      { reduced: true },
      { visible: false },
      { focused: false },
      { idleMs: REST_AFTER_MS },
    ]) {
      expect(mayDrift({ ...inUse, ...change })).toBe(false);
    }
  });

  it("draws smaller when frames are slow, then stands still and sharp", () => {
    let quality: Quality = { level: 0, smooth: true };
    expect(nextQuality(quality, SLOW_FRAME_MS)).toBe(quality);
    const seen: number[] = [];
    while (quality.smooth) {
      seen.push(scaleOf(quality));
      quality = nextQuality(quality, SLOW_FRAME_MS + 1);
    }
    expect(seen).toEqual([...SCALES]);
    expect(scaleOf(quality)).toBe(1);
    expect(nextQuality(quality, 1)).toBe(quality);
  });

  it("does not mistake one long pause for a slow machine", () => {
    const paused = [600, ...Array<number>(SAMPLE - 1).fill(16.7)];
    expect(typicalFrame(paused)).toBe(16.7);
    expect(typicalFrame(Array<number>(SAMPLE).fill(300))).toBe(300);
  });

  it("never draws more pixels than the limit", () => {
    expect(drawingSize(1000, 500, 1, 1)).toEqual([1000, 500]);
    expect(drawingSize(1000, 500, 1, 0.5)).toEqual([500, 250]);
    const [width, height] = drawingSize(3840, 2160, 2, 1);
    expect(width * height).toBeLessThanOrEqual(MAX_PIXELS * 1.01);
    expect(width / height).toBeCloseTo(3840 / 2160, 2);
    expect(drawingSize(0, 0, 1, 1)).toEqual([1, 1]);
  });

  it("settles on its goal", () => {
    let value = 0;
    for (let i = 0; i < 200 && value !== 1; i += 1) value = approach(value, 1, 16, 160);
    expect(value).toBe(1);
  });
});

describe("sculptures", () => {
  it("gives every area its own", () => {
    expect(Object.keys(SCULPTURES)).toEqual(AREAS.map((area) => area.id));
    expect(new Set(Object.values(SCULPTURES)).size).toBe(AREAS.length);
  });

  it("comes further apart the worse the core is", () => {
    expect(GAPS.ok).toBeLessThan(GAPS.pending);
    expect(GAPS.pending).toBeLessThan(GAPS.attention);
    expect(GAPS.attention).toBeLessThan(GAPS.down);
  });

  it("opens Installed's stack for a file and only there", () => {
    expect(gapOf("installed", "down", false)).toBe(0);
    expect(gapOf("installed", "ok", true)).toBe(LIFTED);
    expect(gapOf("home", "down", true)).toBe(GAPS.down);
  });

  it("stays right of the words on every page that has some, or steps back in a small window", () => {
    for (const area of ["home", "discover", "installed", "customize", "preview", "integrations", "settings"]) {
      for (let width = 720; width <= 2560; width += 20) {
        for (const height of [480, 720, 1440]) {
          const { x, radius, strength } = placement(area, width, height);
          if (strength === 1) expect(x - radius).toBeGreaterThanOrEqual(textEnd(width));
          else expect(strength).toBeLessThan(0.5);
        }
      }
      expect(placement(area, 1100, 720).strength).toBe(1);
    }
  });
});

describe("colours", () => {
  it("reads a colour as written and as minified", () => {
    expect(hexToRgb(" #ffffff")).toEqual([1, 1, 1]);
    expect(hexToRgb("#fff")).toEqual([1, 1, 1]);
    expect(hexToRgb("#0b0c0f").map((value) => Math.round(value * 255))).toEqual([11, 12, 15]);
  });

  type Rgb = [number, number, number];
  const css = readFileSync(fileURLToPath(new URL("../src/theme/brand.css", import.meta.url)), "utf8");
  const brand = (name: string): Rgb => hexToRgb(css.match(new RegExp(`--brand-${name}: (#[0-9a-f]{6})`))?.[1] ?? "");
  const luminance = (rgb: Rgb) => {
    const [r, g, b] = rgb.map((value) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)) as Rgb;
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a: Rgb, b: Rgb) => {
    const [high, low] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
    return (high + 0.05) / (low + 0.05);
  };
  const over = (top: Rgb, alpha: number, below: Rgb) => top.map((value, i) => value * alpha + (below[i] ?? 0) * (1 - alpha)) as Rgb;

  it("keeps the selected tab's text readable on every stop of the metal", () => {
    for (const stop of ["silver", "white", "chrome"]) expect(contrast(brand("obsidian"), brand(stop))).toBeGreaterThan(4.5);
    for (const stop of ["obsidian", "titanium-deep", "gunmetal"]) expect(contrast(brand("frost"), brand(stop))).toBeGreaterThan(4.5);
  });

  it("keeps panel text readable over the brightest and darkest metal", () => {
    const overlay = css.match(/--glint-surface-overlay: light-dark\(rgb\(([\d ]+) \/ (\d+)%\), rgb\(([\d ]+) \/ (\d+)%\)\)/);
    if (overlay === null) throw new Error("no overlay colour");
    const colour = (text = "") => text.split(" ").map((value) => Number(value) / 255) as Rgb;
    for (const below of [brand("white"), brand("obsidian")]) {
      const light = over(colour(overlay[1]), Number(overlay[2]) / 100, below);
      const dark = over(colour(overlay[3]), Number(overlay[4]) / 100, below);
      expect(contrast(brand("gunmetal"), light)).toBeGreaterThan(4.5);
      expect(contrast(brand("silver"), dark)).toBeGreaterThan(4.5);
    }
  });
});
