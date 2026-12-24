// The layout part of the profile editor (MGR-008): a small monitor with the
// surfaces where the desktop puts them. They can be dragged and pulled with the
// pointer; everything a drag can do has a key and a control as well. Where
// things land is worked out in layout.ts, so nothing can leave the part of the
// monitor that taskbars and docks leave free.

import { Button } from "@ui-sdk/react/button";
import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { Toggle } from "@ui-sdk/react/toggle";
import type { Anchor, MonitorTarget, PlacementKind, SurfacePlacement } from "@glint/types/surfaces";
import { type CSSProperties, type KeyboardEvent, type PointerEvent, useEffect, useId, useRef, useState } from "react";
import { surfaceName } from "../integrations/words.ts";
import type { PlannedSurface } from "../ipc.ts";
import { EVERYWHERE, isPlaced, type Scope, withoutPlacement, withPlacement, withTarget, withVisible } from "./document.ts";
import type { EditorModel, EditorState } from "./editor.ts";
import { Field, Findings } from "./fields.tsx";
import {
  anchorsOf,
  type Direction,
  type Display,
  displaysOf,
  dragTo,
  gripOf,
  layersOf,
  moveTowards,
  placeOn,
  pullBy,
  type Rect,
  resizeBy,
  samePlace,
  sizesOf,
  STEP,
  withAnchor,
  withLayer,
  withMargin,
  withSize,
} from "./layout.ts";
import { findingsAt, KINDS, placementText, placeName, TARGETS } from "./words.ts";

/** Dragging starts after this many pixels, so a press only selects. */
const SLACK = 4;

const ARROWS: Record<string, Direction> = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };

/** What the arrow keys do to the size, with Shift. */
const SIZES: Record<Direction, { width?: number; height?: number }> = { left: { width: -1 }, right: { width: 1 }, up: { height: -1 }, down: { height: 1 } };

/** What a key makes of a placement; null for a key that means nothing here. */
export function pressed(key: string, shift: boolean, placement: SurfacePlacement, display: Display): SurfacePlacement | null {
  const direction = ARROWS[key];
  if (direction !== undefined) return shift ? resizeBy(placement, display, SIZES[direction]) : moveTowards(placement, display, direction);
  if (key === "+" || key === "=") return withMargin(placement, display, placement.margin + STEP);
  if (key === "-") return withMargin(placement, display, placement.margin - STEP);
  return null;
}

/** On the screen from the start, unlike a launcher or a volume display. */
function rests({ behavior }: PlannedSurface): boolean {
  return behavior.dismissOn.length === 0 && behavior.autoHideMs === undefined;
}

function placementIn(planned: PlannedSurface, scope: Scope): SurfacePlacement {
  return planned.monitors[scope]?.placement ?? planned.placement;
}

/** Whether a surface can be on the monitor `scope` at all; `main`: it is the main one now. */
function belongs(planned: PlannedSurface, scope: Scope, main: boolean): boolean {
  return scope === EVERYWHERE || main || planned.placement.monitor !== "primary" || planned.monitors[scope] !== undefined;
}

const percent = (part: number, whole: number) => `${(part / whole) * 100}%`;

function boxStyle(rect: Rect, display: Display): CSSProperties {
  return {
    left: percent(rect.x, display.width),
    top: percent(rect.y, display.height),
    width: percent(rect.width, display.width),
    height: percent(rect.height, display.height),
  };
}

interface Drag {
  surface: string;
  how: "move" | "size";
  /** Where the pointer went down, in pixels of the window. */
  start: { x: number; y: number };
  from: SurfacePlacement;
  /** Where the surface would be without snapping. */
  free: Rect | null;
  live: SurfacePlacement;
}

interface StageProps {
  display: Display;
  surfaces: [string, SurfacePlacement][];
  selected: string | null;
  help: string;
  onSelect: (surface: string) => void;
  onPlace: (surface: string, placement: SurfacePlacement) => void;
}

function Stage({ display, surfaces, selected, help, onSelect, onPlace }: StageProps) {
  const stage = useRef<HTMLElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);

  const begin = (event: PointerEvent<HTMLElement>, surface: string, from: SurfacePlacement, how: Drag["how"]) => {
    if (event.button !== 0) return;
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    onSelect(surface);
    setDrag({ surface, how, start: { x: event.clientX, y: event.clientY }, from, free: null, live: from });
  };

  const move = (event: PointerEvent<HTMLElement>) => {
    const box = stage.current?.getBoundingClientRect();
    if (drag === null || !box || box.width === 0) return;
    const [right, down] = [event.clientX - drag.start.x, event.clientY - drag.start.y];
    if (drag.free === null && Math.hypot(right, down) < SLACK) return;
    const scale = box.width / display.width;
    const [dx, dy] = [right / scale, down / scale];
    const from = placeOn(drag.from, display);
    if (drag.how === "size") {
      const live = pullBy(drag.from, display, dx, dy);
      setDrag({ ...drag, live, free: placeOn(live, display) });
      return;
    }
    const free = { ...from, x: from.x + dx, y: from.y + dy };
    const pointer = { x: (event.clientX - box.left) / scale, y: (event.clientY - box.top) / scale };
    setDrag({ ...drag, free, live: dragTo(drag.from, display, free, pointer) });
  };

  const end = () => {
    if (drag !== null && drag.free !== null) onPlace(drag.surface, drag.live);
    setDrag(null);
  };

  const key = (event: KeyboardEvent, surface: string, placement: SurfacePlacement) => {
    if (event.key === "Escape" && drag !== null) {
      event.stopPropagation();
      setDrag(null);
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const next = pressed(event.key, event.shiftKey, placement, display);
    if (next === null) return;
    event.preventDefault();
    onPlace(surface, next);
  };

  return (
    <section
      className="monitor"
      ref={stage}
      aria-label={`${display.title}, ${Math.round(display.width)} by ${Math.round(display.height)}`}
      aria-describedby={help}
      style={{ aspectRatio: `${display.width} / ${display.height}` }}
    >
      <div className="monitor-safe" style={boxStyle(display.safe, display)} />
      {surfaces.map(([surface, stored]) => {
        const dragged = drag?.surface === surface && drag.free !== null;
        const placement = dragged ? drag.live : stored;
        const grip = gripOf(placement);
        const sizes = sizesOf(placement);
        return (
          <button
            type="button"
            className="widget"
            key={surface}
            data-layer={placement.kind}
            data-dragged={dragged || undefined}
            aria-pressed={surface === selected}
            aria-label={`${surfaceName(surface)}: ${placementText(placement)}`}
            style={boxStyle(placeOn(placement, display), display)}
            onClick={() => onSelect(surface)}
            onKeyDown={(event) => key(event, surface, placement)}
            onPointerDown={(event) => begin(event, surface, placement, "move")}
            onPointerMove={move}
            onPointerUp={end}
            onPointerCancel={() => setDrag(null)}
          >
            <span className="widget-name">{surfaceName(surface)}</span>
            {surface === selected && (sizes.width || sizes.height) && (
              <span
                className="grip"
                data-x={sizes.width ? grip.x : "middle"}
                data-y={sizes.height ? grip.y : "middle"}
                onPointerDown={(event) => begin(event, surface, placement, "size")}
                onPointerMove={move}
                onPointerUp={end}
                onPointerCancel={() => setDrag(null)}
              />
            )}
          </button>
        );
      })}
      {drag?.how === "move" && drag.free !== null && <div className="ghost" style={boxStyle(drag.free, display)} />}
    </section>
  );
}

interface SegmentsProps<T extends string> {
  label: string;
  value: T;
  items: readonly { value: T; text: string }[];
  className?: string;
  onChange: (value: T) => void;
}

function Segments<T extends string>({ label, value, items, className = "", onChange }: SegmentsProps<T>) {
  return (
    <div className="field">
      <span>{label}</span>
      <SegmentedControl<T>
        className={`segments ${className}`}
        aria-label={label}
        value={value}
        onValueChange={(next) => {
          if (next) onChange(next);
        }}
      >
        <SegmentedControlIndicator className="scheme-indicator" />
        {items.map((item) => (
          <SegmentedControlItem value={item.value} key={item.value}>
            {item.text}
          </SegmentedControlItem>
        ))}
      </SegmentedControl>
    </div>
  );
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

interface ControlsProps {
  surface: string;
  planned: PlannedSurface;
  placement: SurfacePlacement;
  display: Display;
  state: EditorState;
  model: EditorModel;
  onPlace: (surface: string, placement: SurfacePlacement) => void;
}

/** Everything a drag does and more, for the keyboard and for exact numbers. */
function Controls({ surface, planned, placement, display, state, model, onPlace }: ControlsProps) {
  const { scope, document, shown } = state;
  const name = surfaceName(surface);
  const place = (next: SurfacePlacement) => onPlace(surface, next);
  const sizes = sizesOf(placement);
  const now = placeOn(placement, display);
  const layers = layersOf(surface);
  const placed = document !== null && isPlaced(document, scope, surface);
  const visible = planned.monitors[scope]?.visible ?? true;
  const pointer = scope === EVERYWHERE ? `/layout/${surface}` : `/monitors/${scope}/${surface}`;
  const step = (text: string, next: SurfacePlacement, able = true) => (
    <Button className="button quiet" aria-label={`${name}: ${text.toLowerCase()}`} disabled={!able} onClick={() => place(next)}>
      {text}
    </Button>
  );
  return (
    <fieldset className="placing">
      <legend>{name}</legend>
      <p aria-live="polite">{visible ? `${placementText(placement)}.` : "Not shown on this monitor."}</p>
      {scope !== EVERYWHERE && (
        <Toggle className="button quiet" pressed={visible} onPressedChange={(on) => void model.change((draft) => withVisible(draft, scope, surface, on))}>
          Show {name} on this monitor
        </Toggle>
      )}
      {placement.anchor !== undefined && (
        <Segments<Anchor>
          label={`Place of ${name}`}
          className={placement.kind === "edge" ? "" : "nine"}
          value={placement.anchor}
          items={anchorsOf(placement).map((anchor) => ({ value: anchor, text: capital(placeName(anchor)) }))}
          onChange={(anchor) => place(withAnchor(placement, display, anchor))}
        />
      )}
      {layers.length > 1 && (
        <Segments<PlacementKind>
          label={`Layer of ${name}`}
          value={placement.kind}
          items={layers.map((kind) => ({ value: kind, text: KINDS[kind] }))}
          onChange={(kind) => place(withLayer(placement, display, kind))}
        />
      )}
      {scope === EVERYWHERE && (
        <Segments<MonitorTarget>
          label={`Monitors for ${name}`}
          value={placement.monitor}
          items={Object.entries(TARGETS).map(([value, text]) => ({ value: value as MonitorTarget, text }))}
          onChange={(target) => void model.change((draft) => withTarget(draft, surface, target))}
        />
      )}
      {placement.kind !== "desktop" && (
        <>
          <div className="numbers">
            {sizes.width && <Field label="Width" type="number" value={String(Math.round(now.width))} onCommit={(text) => place(withSize(placement, display, { width: Number(text) }))} />}
            {sizes.height && <Field label="Height" type="number" value={String(Math.round(now.height))} onCommit={(text) => place(withSize(placement, display, { height: Number(text) }))} />}
            {placement.anchor !== "center" && (
              <Field label="From the edge" type="number" value={String(placement.margin)} onCommit={(text) => place(withMargin(placement, display, Number(text)))} />
            )}
          </div>
          <div className="section-actions">
            {sizes.width && step("Narrower", resizeBy(placement, display, SIZES.left))}
            {sizes.width && step("Wider", resizeBy(placement, display, SIZES.right))}
            {sizes.height && step("Shorter", resizeBy(placement, display, SIZES.up))}
            {sizes.height && step("Taller", resizeBy(placement, display, SIZES.down))}
          </div>
        </>
      )}
      <Findings items={findingsAt(shown?.plan.diagnostics ?? [], pointer)} />
      <div className="section-actions">
        <Button className="button quiet" disabled={!placed} onClick={() => model.change((draft) => withoutPlacement(draft, scope, surface))}>
          {scope === EVERYWHERE ? "Where the theme puts it" : "As on every monitor"}
        </Button>
      </div>
    </fieldset>
  );
}

export function LayoutEditor({ state, model }: { state: EditorState; model: EditorModel }) {
  const { shown, document, scope, selected, system, checking } = state;
  const help = useId();
  // The core takes a moment; until it answers, a surface stays where it was put.
  const [held, setHeld] = useState<{ scope: Scope; surface: string; placement: SurfacePlacement } | null>(null);
  useEffect(() => {
    if (!checking) setHeld(null);
  }, [checking]);

  if (shown === null || document === null) return null;
  const displays = displaysOf(system?.monitors ?? null, Object.keys(document.monitors ?? {}));
  const display = displays.find(({ key }) => key === scope) ?? displays[0];
  if (display === undefined) return null;

  const planned = Object.entries(shown.plan.surfaces);
  const here = planned.filter(([, surface]) => belongs(surface, scope, display.main));
  const elsewhere = planned.filter(([, surface]) => !belongs(surface, scope, display.main)).map(([id]) => surfaceName(id));
  const placementOf = (id: string, surface: PlannedSurface) => (held?.surface === id && held.scope === scope ? held.placement : placementIn(surface, scope));
  const current = here.find(([id]) => id === selected);
  const onStage = here
    .filter(([id, surface]) => (rests(surface) || id === selected) && surface.monitors[scope]?.visible !== false)
    .map(([id, surface]): [string, SurfacePlacement] => [id, placementOf(id, surface)])
    // What fills the monitor lies behind the others.
    .sort(([, a], [, b]) => Number(b.kind === "desktop") - Number(a.kind === "desktop"));

  const place = (surface: string, placement: SurfacePlacement) => {
    // A key that moves nothing is no change.
    const now = shown.plan.surfaces[surface];
    if (now !== undefined && samePlace(placementOf(surface, now), placement)) return;
    setHeld({ scope, surface, placement });
    void model.change((draft) => withPlacement(draft, scope, surface, placement));
  };

  return (
    <div className="plate section">
      <h3>Places</h3>
      <Segments<Scope>
        label="Monitor"
        value={scope}
        items={[{ value: EVERYWHERE, text: "Every monitor" }, ...displays.map(({ key, title }) => ({ value: key, text: title }))]}
        onChange={(next) => model.show({ scope: next })}
      />
      {scope !== EVERYWHERE && <p>This version of Glint keeps these places in the profile, but shows a surface at its place for every monitor.</p>}
      {scope !== EVERYWHERE && scope !== "primary" && scope !== "secondary" && (
        <p>A place for this one monitor stays with it at every socket. While it is not connected, a surface that is only there is on the main monitor.</p>
      )}
      {!display.connected && <p>{display.title} is not connected, so it is drawn with a common size.</p>}
      <p id={help}>
        Drag a surface to move it and its corner to resize it. With the keyboard: arrows move it, Shift and arrows resize it, plus and minus change its distance from the edge. Undo takes back every step.
      </p>
      <Stage display={display} surfaces={onStage} selected={selected} help={help} onSelect={(surface) => model.show({ selected: surface })} onPlace={place} />
      <ul className="chips" aria-label="Surfaces to place">
        {here.map(([id]) => (
          <li key={id}>
            <Toggle className="button quiet" pressed={id === selected} onPressedChange={(on) => model.show({ selected: on ? id : null })}>
              {surfaceName(id)}
            </Toggle>
          </li>
        ))}
      </ul>
      {elsewhere.length > 0 && <p>On the main monitor only: {elsewhere.join(", ")}.</p>}
      {current ? (
        <Controls surface={current[0]} planned={current[1]} placement={placementOf(...current)} display={display} state={state} model={model} onPlace={place} />
      ) : (
        <p>Choose a surface to place it.</p>
      )}
    </div>
  );
}
