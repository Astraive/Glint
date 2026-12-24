// Where a surface goes on a monitor, and what dragging it or a key makes of
// that (MGR-008). Pure. A placement is an anchor, one distance from the edges
// and a size, so every movement ends at a place that the desktop can really
// give. `placeOn` follows crates/glint-surfaces/src/layout.rs; both are held to
// the cases in crates/glint-surfaces/tests/fixtures/editor-layout.json.

import { ANCHORS, type Anchor, PLACEMENT_KINDS, type PlacementKind, SURFACE_CATALOG, SURFACE_LIMITS, type SurfacePlacement } from "@glint/types/surfaces";
import type { Monitor } from "../ipc.ts";

/** Pixels here are the desktop's own: device independent, before the scale. */
export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Display {
  /** Its key in `profile.json`. */
  key: string;
  title: string;
  width: number;
  height: number;
  /** What taskbars and docks leave free. */
  safe: Rect;
  /** False for a monitor that is not there now, drawn with a common size. */
  connected: boolean;
  /** It is the main monitor now. */
  main: boolean;
}

/** Everything snaps to this grid. */
export const STEP = 8;

const SMALLEST = 16;

/** Nothing covers more of a monitor than this (SEC-003, MAX_COVERED). */
const COVERED = 0.8;

/** For a surface that takes its size from its content, which is not known here. */
const NOMINAL = { width: 360, height: 240 };

const ABSENT: Pick<Display, "width" | "height" | "safe"> = { width: 1920, height: 1080, safe: { x: 0, y: 0, width: 1920, height: 1080 } };

const ORDER = ["second", "third", "fourth"];

/**
 * The two roles a profile can name on every computer, then the connected monitors
 * by themselves (PRF-005) and any other one in `named`.
 */
export function displaysOf(monitors: readonly Monitor[] | null, named: readonly string[] = []): Display[] {
  const shape = (monitor: Monitor | undefined) => {
    if (monitor === undefined) return { ...ABSENT, connected: false };
    const { width, height, scale, work } = monitor;
    const [x, y, workWidth, workHeight] = work ?? [0, 0, width, height];
    return {
      width: width / scale,
      height: height / scale,
      safe: { x: x / scale, y: y / scale, width: workWidth / scale, height: workHeight / scale },
      connected: true,
    };
  };
  const all = monitors ?? [];
  const main = all.find(({ primary }) => primary);
  // The core counts them in the order of their keys.
  const others = all.filter(({ primary }) => !primary).sort((a, b) => ((a.key ?? "") < (b.key ?? "") ? -1 : 1));
  const own = [...(main ? [main] : []), ...others].flatMap((monitor) => (monitor.key ? [{ ...monitor, key: monitor.key }] : []));
  const now = (monitor: Monitor) => (monitor.primary ? "main" : (ORDER[others.findIndex(({ key }) => key === monitor.key)] ?? "another one"));
  const roles = ["primary", "secondary", ...own.map(({ key }) => key)];
  return [
    { key: "primary", title: "Main monitor", main: true, ...shape(main) },
    { key: "secondary", title: "Second monitor", main: false, ...shape(others[0]) },
    ...own.map((monitor) => ({ key: monitor.key, title: `${monitor.width} × ${monitor.height}, now ${now(monitor)}`, main: monitor.primary, ...shape(monitor) })),
    // Which one it is only that monitor's own computer can tell.
    ...named.filter((key) => !roles.includes(key)).map((key) => ({ key, title: `Monitor ${key}`, main: false, ...shape(undefined) })),
  ];
}

/** 0: at the left or top, 1: in the middle, 2: at the right or bottom. */
type Side = 0 | 1 | 2;

const COLUMN: Record<string, Side> = { left: 0, right: 2 };
const ROW: Record<string, Side> = { top: 0, bottom: 2 };

function sidesOf(anchor: Anchor | undefined): [Side, Side] {
  const words = (anchor ?? "center").split("-");
  const find = (names: Record<string, Side>) => words.map((word) => names[word]).find((side) => side !== undefined) ?? 1;
  return [find(COLUMN), find(ROW)];
}

/** ANCHORS is a grid read row by row. */
function anchorAt(column: Side, row: Side): Anchor {
  return ANCHORS[row * 3 + column] ?? "center";
}

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));
const snap = (value: number) => Math.round(value / STEP) * STEP;

function sizeOf(explicit: number | undefined, nominal: number, min: number | undefined, max: number | undefined): number {
  return explicit ?? clamp(nominal, min ?? 1, max ?? SURFACE_LIMITS.maxLogicalPx);
}

function fit(start: number, extent: number, side: Side, wanted: number | null, margin: number): [number, number] {
  if (wanted === null) return [start, extent];
  const size = Math.min(wanted, extent);
  const gap = Math.min(margin, extent - size);
  return [side === 0 ? start + gap : side === 1 ? start + (extent - size) / 2 : start + extent - gap - size, size];
}

const isVertical = (anchor: Anchor | undefined) => anchor === "left" || anchor === "right";

/** Where `placement` puts a surface on `display`. */
export function placeOn(placement: SurfacePlacement, { width, height, safe }: Pick<Display, "width" | "height" | "safe">): Rect {
  if (placement.kind === "desktop") return { x: 0, y: 0, width, height };
  const edge = placement.kind === "edge";
  const along = isVertical(placement.anchor);
  let wide: number | null = edge && !along ? null : sizeOf(placement.width, NOMINAL.width, placement.minWidth, placement.maxWidth);
  let high: number | null = edge && along ? null : sizeOf(placement.height, NOMINAL.height, placement.minHeight, placement.maxHeight);
  if (Math.min(wide ?? safe.width, safe.width) > width * COVERED && Math.min(high ?? safe.height, safe.height) > height * COVERED) {
    if (high !== null) high = height * COVERED;
    else wide = width * COVERED;
  }
  const [column, row] = sidesOf(placement.anchor);
  const [x, shownWidth] = fit(safe.x, safe.width, column, wide, placement.margin);
  const [y, shownHeight] = fit(safe.y, safe.height, row, high, placement.margin);
  return { x, y, width: shownWidth, height: shownHeight };
}

/** The largest distance from the edges that still moves the surface. */
function room(placement: SurfacePlacement, display: Display): number {
  const [column, row] = sidesOf(placement.anchor);
  const { width, height } = placeOn(placement, display);
  const free = [...(column === 1 ? [] : [display.safe.width - width]), ...(row === 1 ? [] : [display.safe.height - height])];
  return free.length === 0 ? 0 : Math.min(SURFACE_LIMITS.maxMarginPx, Math.floor(Math.min(...free)));
}

/** `margin` from the edges it is anchored to, never so far that it leaves the monitor. */
export function withMargin(placement: SurfacePlacement, display: Display, margin: number): SurfacePlacement {
  if (placement.kind === "desktop") return placement;
  return { ...placement, margin: clamp(Math.round(margin), 0, room(placement, display)) };
}

/** Where a surface of this kind can be anchored. */
export function anchorsOf({ kind }: SurfacePlacement): readonly Anchor[] {
  if (kind === "desktop") return [];
  return kind === "edge" ? ["top", "left", "right", "bottom"] : ANCHORS;
}

/** The same surface at another of its anchors, as far from the edge as before. */
export function withAnchor(placement: SurfacePlacement, display: Display, anchor: Anchor): SurfacePlacement {
  if (!anchorsOf(placement).includes(anchor)) return placement;
  if (placement.kind !== "edge" || isVertical(anchor) === isVertical(placement.anchor)) return withMargin({ ...placement, anchor }, display, placement.margin);
  // Another edge: the thickness goes with it.
  const { width, height, ...rest } = placement;
  const thickness = width ?? height ?? SMALLEST;
  return withMargin({ ...rest, anchor, ...(isVertical(anchor) ? { width: thickness } : { height: thickness }) }, display, placement.margin);
}

export type Direction = "left" | "right" | "up" | "down";

const TOWARDS: Record<Direction, [number, number]> = { left: [-1, 0], right: [1, 0], up: [0, -1], down: [0, 1] };

/** One place further in a direction: the next of the nine, or for a bar the edge there. */
export function moveTowards(placement: SurfacePlacement, display: Display, direction: Direction): SurfacePlacement {
  if (placement.kind === "edge") return withAnchor(placement, display, ({ left: "left", right: "right", up: "top", down: "bottom" } as const)[direction]);
  const [dx, dy] = TOWARDS[direction];
  const [column, row] = sidesOf(placement.anchor);
  return withAnchor(placement, display, anchorAt(clamp(column + dx, 0, 2) as Side, clamp(row + dy, 0, 2) as Side));
}

/** The place nearest to where the pointer dropped it. `rect` is where it was dragged to. */
export function dragTo(placement: SurfacePlacement, display: Display, rect: Rect, pointer: { x: number; y: number }): SurfacePlacement {
  const { safe } = display;
  if (placement.kind === "desktop") return placement;
  if (placement.kind === "edge") {
    const gaps: [Anchor, number][] = [
      ["top", pointer.y - safe.y],
      ["bottom", safe.y + safe.height - pointer.y],
      ["left", pointer.x - safe.x],
      ["right", safe.x + safe.width - pointer.x],
    ];
    const [anchor] = gaps.reduce((nearest, gap) => (gap[1] < nearest[1] ? gap : nearest));
    const moved = withAnchor(placement, display, anchor);
    if (anchor !== placement.anchor) return moved;
    const gap = { top: rect.y - safe.y, left: rect.x - safe.x, right: safe.x + safe.width - rect.x - rect.width, bottom: safe.y + safe.height - rect.y - rect.height };
    return withMargin(moved, display, snap(gap[anchor as keyof typeof gap]));
  }
  const third = (center: number, start: number, extent: number): Side => (center < start + extent / 3 ? 0 : center > start + (extent * 2) / 3 ? 2 : 1);
  const column = third(rect.x + rect.width / 2, safe.x, safe.width);
  const row = third(rect.y + rect.height / 2, safe.y, safe.height);
  const gaps = [
    ...(column === 1 ? [] : [column === 0 ? rect.x - safe.x : safe.x + safe.width - rect.x - rect.width]),
    ...(row === 1 ? [] : [row === 0 ? rect.y - safe.y : safe.y + safe.height - rect.y - rect.height]),
  ];
  return withMargin({ ...placement, anchor: anchorAt(column, row) }, display, gaps.length === 0 ? 0 : snap(Math.min(...gaps)));
}

/** Which of its sizes a surface has. */
export function sizesOf({ kind, anchor }: SurfacePlacement): { width: boolean; height: boolean } {
  if (kind === "desktop") return { width: false, height: false };
  return kind === "edge" ? { width: isVertical(anchor), height: !isVertical(anchor) } : { width: true, height: true };
}

/** Another size, held to what the theme and the monitor allow. */
export function withSize(placement: SurfacePlacement, display: Display, size: { width?: number; height?: number }): SurfacePlacement {
  const has = sizesOf(placement);
  const hold = (value: number, extent: number, min: number | undefined, max: number | undefined) =>
    clamp(Math.round(value), Math.max(SMALLEST, min ?? 0), Math.min(Math.floor(extent), max ?? SURFACE_LIMITS.maxLogicalPx));
  let sized = placement;
  if (has.width && size.width !== undefined) sized = { ...sized, width: hold(size.width, display.safe.width, placement.minWidth, placement.maxWidth) };
  if (has.height && size.height !== undefined) sized = { ...sized, height: hold(size.height, display.safe.height, placement.minHeight, placement.maxHeight) };
  // The desktop would cut a surface that covers the monitor; say that size.
  const shown = placeOn(sized, display);
  if (sized.width !== undefined && shown.width < sized.width) sized = { ...sized, width: Math.floor(shown.width) };
  if (sized.height !== undefined && shown.height < sized.height) sized = { ...sized, height: Math.floor(shown.height) };
  return withMargin(sized, display, sized.margin);
}

/** The next line of the grid, up or down. */
const next = (value: number, steps: number) => ((steps > 0 ? Math.floor(value / STEP) : Math.ceil(value / STEP)) + steps) * STEP;

/** One step wider, narrower, taller or shorter. */
export function resizeBy(placement: SurfacePlacement, display: Display, steps: { width?: number; height?: number }): SurfacePlacement {
  const now = placeOn(placement, display);
  return withSize(placement, display, {
    ...(steps.width ? { width: next(now.width, steps.width) } : {}),
    ...(steps.height ? { height: next(now.height, steps.height) } : {}),
  });
}

/** The corner to pull: the one that is not held by an edge. */
export function gripOf({ anchor }: SurfacePlacement): { x: "left" | "right"; y: "top" | "bottom" } {
  const [column, row] = sidesOf(anchor);
  return { x: column === 2 ? "left" : "right", y: row === 2 ? "top" : "bottom" };
}

/** The size after the grip was pulled by `dx` and `dy`; what is in the middle grows to both sides. */
export function pullBy(placement: SurfacePlacement, display: Display, dx: number, dy: number): SurfacePlacement {
  const [column, row] = sidesOf(placement.anchor);
  const now = placeOn(placement, display);
  const factor = (side: Side) => (side === 0 ? 1 : side === 1 ? 2 : -1);
  return withSize(placement, display, { width: snap(now.width + dx * factor(column)), height: snap(now.height + dy * factor(row)) });
}

/** How a surface can lie among the windows: the kinds of placement it may have. */
export function layersOf(surface: string): readonly PlacementKind[] {
  return Object.hasOwn(SURFACE_CATALOG, surface) ? SURFACE_CATALOG[surface as keyof typeof SURFACE_CATALOG].placements : PLACEMENT_KINDS;
}

/** The same surface in another layer, close to where and as large as it was. */
export function withLayer(placement: SurfacePlacement, display: Display, kind: PlacementKind): SurfacePlacement {
  if (kind === placement.kind) return placement;
  const { monitor, margin } = placement;
  if (kind === "desktop") return { kind, monitor, margin: 0 };
  const now = placeOn(placement, display);
  const [column, row] = sidesOf(placement.anchor);
  if (kind === "edge") {
    const anchor = row === 0 ? "top" : row === 2 ? "bottom" : column === 0 ? "left" : column === 2 ? "right" : "bottom";
    const thickness = Math.min(Math.round(isVertical(anchor) ? now.width : now.height), 96);
    return withMargin({ kind, anchor, monitor, margin, ...(isVertical(anchor) ? { width: thickness } : { height: thickness }) }, display, margin);
  }
  if (placement.kind !== "edge" && placement.kind !== "desktop") return { ...placement, kind };
  const half = { width: display.safe.width / 2, height: display.safe.height / 2 };
  return withSize({ kind, anchor: placement.anchor ?? "center", monitor, margin }, display, {
    width: snap(Math.min(now.width, half.width)),
    height: snap(Math.min(now.height, half.height)),
  });
}

/** What `profile.json` says for a placement: every key that decides it, so nothing of the theme's gets in between. */
export function placementKeys({ kind, anchor, margin, width, height }: SurfacePlacement): Record<string, string | number> {
  if (kind === "desktop") return { kind };
  return { kind, ...(anchor ? { anchor } : {}), margin, ...(width === undefined ? {} : { width }), ...(height === undefined ? {} : { height }) };
}

/** Whether both put a surface in the same way in the same place. */
export function samePlace(a: SurfacePlacement, b: SurfacePlacement): boolean {
  return JSON.stringify(placementKeys(a)) === JSON.stringify(placementKeys(b));
}
