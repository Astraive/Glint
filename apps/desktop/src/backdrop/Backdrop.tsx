// The living picture behind the manager: one chrome sculpture that flows
// into another when the area changes, leans towards the pointer, comes apart
// on Home when the core is unwell and on Installed to take in a file. It is decoration: hidden from
// assistive technology, never the only sign of a state, and still whenever
// motion is off, the window is not in use or drawing would be slow.

import { useEffect, useRef, useState } from "react";
import type { Tone } from "../status.ts";
import {
  approach,
  drawingSize,
  gapOf,
  hexToRgb,
  mayDrift,
  nextQuality,
  placement,
  type Quality,
  RETRY_AFTER_MS,
  SAMPLE,
  SCULPTURES,
  scaleOf,
  typicalFrame,
} from "./motion.ts";
import { createRenderer } from "./renderer.ts";

const RAMP = ["obsidian", "graphite", "gunmetal", "titanium", "silver", "chrome", "white"];
const MORPH_MS = 900;
/** Drift needs no more than about 30 frames a second. */
const DRIFT_FRAME_MS = 32;

export interface BackdropProps {
  area: string;
  tone: Tone | "pending";
  light: boolean;
  /** The user's Motion switch. */
  motion: boolean;
  /** A file is over the window or being reviewed; Installed opens up for it. */
  receiving: boolean;
}

interface Scene {
  update(wanted: BackdropProps): void;
  stop(): void;
}

function metalRamp(): Float32Array {
  const style = getComputedStyle(document.documentElement);
  return new Float32Array(RAMP.flatMap((name) => hexToRgb(style.getPropertyValue(`--brand-${name}`))));
}

interface SceneEvents {
  /** The first picture is on screen, or there will be none. */
  onReady(drawn: boolean): void;
  /** The graphics driver came back after a reset; the scene must be built again. */
  onRestored(): void;
}

function startScene(canvas: HTMLCanvasElement, first: BackdropProps, { onReady, onRestored }: SceneEvents): Scene {
  const renderer = createRenderer(canvas, metalRamp());
  if (renderer === null) {
    onReady(false);
    return { update() {}, stop() {} };
  }

  let wanted = first;
  let ready = false;
  let frame = 0;
  let last = 0;
  let lastDrawn = 0;
  let lastInput = performance.now();
  let quality: Quality = { level: 0, smooth: true };
  let samples: number[] = [];
  let judgedAt = 0;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const pointer = { x: 0, y: 0 };
  const shown = {
    ...placement(first.area, innerWidth, innerHeight),
    gap: gapOf(first.area, first.tone, first.receiving),
    light: first.light ? 1 : 0,
    tiltX: 0,
    tiltY: 0,
    from: SCULPTURES[first.area] ?? 0,
    to: SCULPTURES[first.area] ?? 0,
    mix: 0,
    time: 6,
    drift: 0,
  };

  const still = () => !wanted.motion || reduced.matches || !quality.smooth;

  const draw = () => {
    const density = canvas.width / Math.max(1, canvas.clientWidth);
    const eased = shown.mix * shown.mix * (3 - 2 * shown.mix);
    renderer.draw({
      center: [shown.x * density, canvas.height - shown.y * density],
      radius: shown.radius * density,
      time: shown.time,
      tilt: [shown.tiltX, shown.tiltY],
      from: shown.from,
      to: shown.to,
      mix: eased,
      gap: shown.gap,
      light: shown.light,
      strength: shown.strength,
    });
  };

  /** Move everything `ms` closer to what is wanted; true while something still moves. */
  const step = (ms: number, instant: boolean): boolean => {
    const place = placement(wanted.area, canvas.clientWidth, canvas.clientHeight);
    const goals = {
      ...place,
      gap: gapOf(wanted.area, wanted.tone, wanted.receiving),
      light: wanted.light ? 1 : 0,
      tiltX: instant ? 0 : pointer.x,
      tiltY: instant ? 0 : pointer.y,
    };
    let moving = false;
    for (const key of ["x", "y", "radius", "strength", "gap", "light", "tiltX", "tiltY"] as const) {
      shown[key] = instant ? goals[key] : approach(shown[key], goals[key], ms, key === "light" ? 60 : 160);
      moving ||= shown[key] !== goals[key];
    }
    const next = SCULPTURES[wanted.area] ?? 0;
    if (instant) {
      shown.from = next;
      shown.to = next;
      shown.mix = 0;
    } else {
      if (shown.from === shown.to) shown.to = next;
      if (shown.from !== shown.to) {
        // Finish quickly when the user has already moved on to another area.
        shown.mix += (ms / MORPH_MS) * (shown.to === next ? 1 : 3);
        moving = true;
        if (shown.mix >= 1) {
          shown.from = shown.to;
          shown.mix = 0;
        }
      }
    }
    return moving;
  };

  const tick = (now: number) => {
    frame = 0;
    if (!ready) return;
    const ms = last === 0 ? 16 : now - last;
    if (last !== 0) samples.push(ms);
    if (samples.length === SAMPLE) {
      const before = quality;
      quality = nextQuality(quality, typicalFrame(samples));
      samples = [];
      if (quality !== before) {
        judgedAt = now;
        refit();
      }
    }
    last = now;

    const instant = still();
    const drifting = mayDrift({
      enabled: wanted.motion && quality.smooth,
      reduced: reduced.matches,
      visible: document.visibilityState === "visible",
      focused: document.hasFocus(),
      idleMs: now - lastInput,
    });
    const moving = step(Math.min(ms, 100), instant);
    shown.drift = instant ? 0 : approach(shown.drift, drifting ? 1 : 0, Math.min(ms, 100), 300);
    shown.time += (Math.min(ms, 100) / 1000) * shown.drift;

    if (moving || instant || now - lastDrawn >= DRIFT_FRAME_MS) {
      draw();
      lastDrawn = now;
    }
    if (moving || shown.drift > 0 || drifting) frame = requestAnimationFrame(tick);
    else rest();
  };

  const rest = () => {
    last = 0;
    samples = [];
  };

  const wake = () => {
    if (frame === 0 && ready) frame = requestAnimationFrame(tick);
  };

  function refit() {
    const [width, height] = drawingSize(canvas.clientWidth, canvas.clientHeight, devicePixelRatio, scaleOf(quality));
    if (canvas.width === width && canvas.height === height) return;
    canvas.width = width;
    canvas.height = height;
    // Resizing clears the canvas, so draw again before the next paint.
    if (ready) {
      Object.assign(shown, placement(wanted.area, canvas.clientWidth, canvas.clientHeight));
      draw();
    }
  }

  const onPointer = (event: PointerEvent) => {
    pointer.x = (event.clientX / innerWidth) * 2 - 1;
    pointer.y = 1 - (event.clientY / innerHeight) * 2;
    onInput();
  };
  const onInput = () => {
    lastInput = performance.now();
    refit(); // The window may have moved to a screen with another scale.
    if (!still()) wake();
  };
  const onFocus = () => {
    if (quality.level > 0 && performance.now() - judgedAt > RETRY_AFTER_MS) quality = { level: 0, smooth: true };
    onInput();
  };
  const onLost = (event: Event) => {
    event.preventDefault();
    ready = false;
    onReady(false);
  };

  const resize = new ResizeObserver(refit);
  resize.observe(canvas);
  addEventListener("pointermove", onPointer, { passive: true });
  addEventListener("keydown", onInput);
  addEventListener("focus", onFocus);
  reduced.addEventListener("change", wake);
  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onRestored);

  let stopped = false;
  void renderer.ready.then((linked) => {
    if (stopped) return;
    ready = linked;
    if (linked) {
      refit();
      step(0, true);
      draw();
      wake();
    }
    onReady(linked);
  });

  return {
    update(next) {
      wanted = next;
      lastInput = performance.now();
      wake();
    },
    stop() {
      stopped = true;
      cancelAnimationFrame(frame);
      resize.disconnect();
      removeEventListener("pointermove", onPointer);
      removeEventListener("keydown", onInput);
      removeEventListener("focus", onFocus);
      reduced.removeEventListener("change", wake);
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.removeEventListener("webglcontextrestored", onRestored);
      renderer.dispose();
    },
  };
}

export function Backdrop({ area, tone, light, motion, receiving }: BackdropProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const scene = useRef<Scene | null>(null);
  const latest = useRef<BackdropProps>({ area, tone, light, motion, receiving });
  const [mode, setMode] = useState<"loading" | "drawn" | "plain">("loading");
  const [round, setRound] = useState(0);

  useEffect(() => {
    latest.current = { area, tone, light, motion, receiving };
    scene.current?.update(latest.current);
  }, [area, tone, light, motion, receiving]);

  useEffect(() => {
    if (canvas.current === null) return;
    scene.current = startScene(canvas.current, latest.current, {
      onReady: (drawn) => setMode(drawn ? "drawn" : "plain"),
      onRestored: () => setRound(round + 1),
    });
    return () => {
      scene.current?.stop();
      scene.current = null;
    };
  }, [round]);

  return (
    <div className="backdrop" data-mode={mode} aria-hidden="true">
      <canvas ref={canvas} />
    </div>
  );
}
