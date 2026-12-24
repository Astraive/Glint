// The layout editor's rules (MGR-008): every key does what a drag can do, and
// nothing leaves the part of the monitor that is free. That this is where the
// desktop puts things is tested with the same cases in
// crates/glint-surfaces/tests/placement.rs; the pointer and the keys in the
// real window in e2e/window.mjs.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ANCHORS, type SurfacePlacement } from "@glint/types/surfaces";
import { describe, expect, it } from "vitest";
import {
  anchorsOf,
  type Direction,
  type Display,
  displaysOf,
  dragTo,
  gripOf,
  layersOf,
  moveTowards,
  placementKeys,
  placeOn,
  pullBy,
  resizeBy,
  STEP,
  withAnchor,
  withLayer,
  withMargin,
  withSize,
} from "../src/customize/layout.ts";

const [MAIN, SECOND] = displaysOf([
  { width: 1920, height: 1080, scale: 1, work: [0, 0, 1920, 1032], primary: true },
  { width: 2560, height: 1440, scale: 1.25, work: [60, 0, 2500, 1440], primary: false },
]) as [Display, Display];

const PANEL: SurfacePlacement = { kind: "edge", anchor: "top", monitor: "primary", height: 40, margin: 0 };
const DOCK: SurfacePlacement = { kind: "floating", anchor: "bottom", monitor: "primary", width: 640, height: 72, margin: 12 };

function inside(placement: SurfacePlacement, display: Display): boolean {
  const { x, y, width, height } = placeOn(placement, display);
  const { safe } = display;
  const close = 0.001;
  return width > 0 && height > 0 && x >= safe.x - close && y >= safe.y - close && x + width <= safe.x + safe.width + close && y + height <= safe.y + safe.height + close;
}

describe("a place", () => {
  it("is where the desktop puts it", () => {
    const file = fileURLToPath(new URL("../../../crates/glint-surfaces/tests/fixtures/editor-layout.json", import.meta.url));
    const cases = JSON.parse(readFileSync(file, "utf8")) as {
      display: { native: [number, number]; scale: number; work: [number, number, number, number] };
      placement: Partial<SurfacePlacement> & Pick<SurfacePlacement, "kind">;
      bounds: number[];
    }[];
    expect(cases.length).toBeGreaterThan(10);
    for (const { display, placement, bounds } of cases) {
      const [width, height] = display.native;
      const [shape] = displaysOf([{ width, height, scale: display.scale, work: display.work, primary: true }]) as [Display];
      const { x, y, width: wide, height: high } = placeOn({ monitor: "primary", margin: 0, ...placement }, shape);
      for (const [i, found] of [x, y, wide, high].entries()) expect(found, JSON.stringify(placement)).toBeCloseTo(bounds[i] ?? Number.NaN, 3);
    }
  });

  it("is drawn for a monitor that is not there, and says so", () => {
    const [main, second, own] = displaysOf(null, ["secondary", "display-7f3a"]);
    expect(main).toMatchObject({ key: "primary", width: 1920, connected: false });
    expect(second?.key).toBe("secondary");
    expect(own).toMatchObject({ key: "display-7f3a", connected: false });
    expect(SECOND).toMatchObject({ width: 2048, height: 1152, safe: { x: 48, width: 2000 }, connected: true });
  });
});

describe("a monitor's own key", () => {
  const shape = { width: 2560, height: 1440, scale: 1 };
  const desk = { ...shape, key: "display-00a1" };
  const laptop = { width: 1920, height: 1200, scale: 1.5, key: "display-00b2" };

  it("is offered beside the roles, and stays when the roles change", () => {
    const docked = displaysOf([
      { ...laptop, primary: false },
      { ...desk, primary: true },
    ]);
    expect(docked.map(({ key, title, main }) => [key, title, main])).toEqual([
      ["primary", "Main monitor", true],
      ["secondary", "Second monitor", false],
      ["display-00a1", "2560 × 1440, now main", true],
      ["display-00b2", "1920 × 1200, now second", false],
    ]);
    const undocked = displaysOf([{ ...laptop, primary: true }], ["display-00a1"]);
    expect(undocked.map(({ key, main, connected }) => [key, main, connected])).toEqual([
      ["primary", true, true],
      ["secondary", false, false],
      ["display-00b2", true, true],
      ["display-00a1", false, false],
    ]);
  });

  it("decides which other monitor is the second, as in the core", () => {
    const three = displaysOf([
      { ...shape, key: "display-00c3", primary: false },
      { ...laptop, primary: false },
      { ...desk, primary: true },
    ]);
    expect(three[1]).toMatchObject({ key: "secondary", width: 1280 });
    expect(three.map(({ title }) => title).slice(2)).toEqual(["2560 × 1440, now main", "1920 × 1200, now second", "2560 × 1440, now third"]);
  });

  it("is left out where the system does not say which monitor it is", () => {
    expect(displaysOf([{ ...shape, key: null, primary: true }]).map(({ key }) => key)).toEqual(["primary", "secondary"]);
  });
});

describe("the keyboard", () => {
  it("reaches every place and every edge", () => {
    const route: [Direction, string][] = [
      ["left", "bottom-left"],
      ["up", "left"],
      ["up", "top-left"],
      ["up", "top-left"],
      ["right", "top"],
      ["right", "top-right"],
      ["down", "right"],
      ["left", "center"],
      ["down", "bottom"],
      ["right", "bottom-right"],
    ];
    let dock = DOCK;
    const seen = new Set<string | undefined>([dock.anchor]);
    for (const [direction, anchor] of route) {
      dock = moveTowards(dock, MAIN, direction);
      expect(dock.anchor).toBe(anchor);
      seen.add(anchor);
    }
    expect([...seen].sort()).toEqual([...ANCHORS].sort());
    expect(moveTowards(PANEL, MAIN, "left")).toEqual({ kind: "edge", anchor: "left", monitor: "primary", width: 40, margin: 0 });
    expect(moveTowards(moveTowards(PANEL, MAIN, "left"), MAIN, "down")).toEqual({ ...PANEL, anchor: "bottom" });
  });

  it("resizes by a step, only what the surface has", () => {
    expect(resizeBy(DOCK, MAIN, { width: 1 })).toEqual({ ...DOCK, width: 640 + STEP });
    expect(resizeBy(DOCK, MAIN, { height: -1 })).toEqual({ ...DOCK, height: 72 - STEP });
    expect(resizeBy(PANEL, MAIN, { height: 1 })).toEqual({ ...PANEL, height: 48 });
    expect(resizeBy(PANEL, MAIN, { width: 1 })).toEqual(PANEL);
    // Unless the theme says how small or large it can be.
    expect(resizeBy({ ...DOCK, minWidth: 640 }, MAIN, { width: -1 }).width).toBe(640);
    expect(withSize({ ...DOCK, maxHeight: 80 }, MAIN, { height: 500 }).height).toBe(80);
  });
});

describe("the pointer", () => {
  it("snaps to the nearest place and the grid", () => {
    const at = placeOn(DOCK, MAIN);
    const drop = (x: number, y: number) => dragTo(DOCK, MAIN, { ...at, x, y }, { x: x + 10, y: y + 10 });
    expect(drop(21, 19)).toEqual({ ...DOCK, anchor: "top-left", margin: 16 });
    expect(drop(640, 900)).toEqual({ ...DOCK, anchor: "bottom", margin: 64 });
    expect(drop(700, 500)).toEqual({ ...DOCK, anchor: "center", margin: 0 });
    // Beyond the monitor is at its edge.
    expect(drop(4000, 4000)).toEqual({ ...DOCK, anchor: "bottom-right", margin: 0 });
  });

  it("takes a bar to the edge that the pointer is next to", () => {
    const bar = placeOn(PANEL, MAIN);
    expect(dragTo(PANEL, MAIN, { ...bar, x: -900 }, { x: 30, y: 500 })).toMatchObject({ anchor: "left", width: 40 });
    expect(dragTo(PANEL, MAIN, { ...bar, y: 990 }, { x: 900, y: 1000 })).toMatchObject({ anchor: "bottom", height: 40 });
    expect(dragTo(PANEL, MAIN, { ...bar, y: 17 }, { x: 900, y: 30 })).toEqual({ ...PANEL, margin: 16 });
  });

  it("pulls the corner that no edge holds", () => {
    expect(gripOf(DOCK)).toEqual({ x: "right", y: "top" });
    expect(gripOf({ ...DOCK, anchor: "top-right" })).toEqual({ x: "left", y: "bottom" });
    // The dock is held in the middle, so it grows to both sides, and upwards.
    expect(pullBy(DOCK, MAIN, 16, -16)).toMatchObject({ width: 672, height: 88 });
    expect(pullBy({ ...DOCK, anchor: "top-right" }, MAIN, -16, 16)).toMatchObject({ width: 656, height: 88 });
  });
});

describe("safe bounds", () => {
  it("hold for every surface, place, layer, size and distance", () => {
    for (const display of [MAIN, SECOND]) {
      for (const start of [PANEL, DOCK, { ...DOCK, width: undefined, height: undefined }] as SurfacePlacement[]) {
        for (const layer of ["edge", "floating", "overlay", "popup"] as const) {
          const layered = withLayer(start, display, layer);
          for (const anchor of anchorsOf(layered)) {
            let placement = withAnchor(layered, display, anchor);
            expect(inside(placement, display)).toBe(true);
            for (const size of [0, 1, 300, 1900, 99_999]) {
              placement = withSize(placement, display, { width: size, height: size });
              expect(inside(placement, display), JSON.stringify(placement)).toBe(true);
              for (const margin of [-50, 0, 700, 99_999]) {
                const moved = withMargin(placement, display, margin);
                expect(inside(moved, display), JSON.stringify(moved)).toBe(true);
                expect(moved.margin).toBeGreaterThanOrEqual(0);
              }
            }
          }
        }
        for (const x of [-9000, 0, 800, 9000]) {
          for (const y of [-9000, 0, 500, 9000]) {
            const dropped = dragTo(start, display, { ...placeOn(start, display), x, y }, { x, y });
            expect(inside(dropped, display), JSON.stringify(dropped)).toBe(true);
          }
        }
      }
    }
  });
});

describe("layers", () => {
  it("are those a surface can have, and changing one keeps the rest", () => {
    expect(layersOf("panel")).toEqual(["edge", "floating"]);
    expect(layersOf("custom:dev.example.clock")).toHaveLength(5);
    expect(withLayer(DOCK, MAIN, "edge")).toEqual({ kind: "edge", anchor: "bottom", monitor: "primary", height: 72, margin: 12 });
    expect(withLayer(DOCK, MAIN, "overlay")).toEqual({ ...DOCK, kind: "overlay" });
    expect(withLayer(PANEL, MAIN, "floating")).toEqual({ kind: "floating", anchor: "top", monitor: "primary", width: 960, height: 40, margin: 0 });
    expect(withLayer(DOCK, MAIN, "desktop")).toEqual({ kind: "desktop", monitor: "primary", margin: 0 });
  });

  it("are written with every key that decides the place", () => {
    expect(placementKeys(PANEL)).toEqual({ kind: "edge", anchor: "top", margin: 0, height: 40 });
    expect(placementKeys(withLayer(DOCK, MAIN, "desktop"))).toEqual({ kind: "desktop" });
  });
});
