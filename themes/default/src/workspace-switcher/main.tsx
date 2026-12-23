import { useGlint, useWorkspaces } from "@glint/sdk/react";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { Dialog } from "../shared/dialog.tsx";
import { show } from "../shared/page.tsx";
import "./workspace-switcher.css";

const ID = "workspace-switcher";

const STEPS: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

function Switcher({
  active,
  count,
  switchTo,
}: {
  readonly active: number;
  readonly count: number;
  /** `null` when the workspaces can be seen but not changed. */
  readonly switchTo: ((index: number) => Promise<{ readonly ok: boolean }>) | null;
}) {
  const glint = useGlint();
  const [failed, setFailed] = useState(false);
  const list = useRef<HTMLFieldSetElement>(null);
  const buttons = () => [...(list.current?.querySelectorAll("button") ?? [])];
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when it opens.
  useEffect(() => buttons()[active - 1]?.focus(), []);

  const onKeyDown = (event: KeyboardEvent) => {
    const all = buttons();
    const at = all.findIndex((button) => button === document.activeElement);
    const step = STEPS[event.key];
    const next =
      step !== undefined
        ? (at + step + all.length) % all.length
        : { Home: 0, End: all.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    all[next]?.focus();
  };

  const go = async (index: number) => {
    const { ok } = (await switchTo?.(index)) ?? { ok: false };
    setFailed(!ok);
    if (ok) void glint.surfaces.close(ID);
  };

  return (
    <Dialog id={ID} label="Workspaces" className="switcher">
      <fieldset ref={list} aria-label="Workspaces" className="places" onKeyDown={onKeyDown}>
        {Array.from({ length: count }, (_, at) => at + 1).map((index) => (
          <button
            key={index}
            type="button"
            aria-label={`Workspace ${index}`}
            aria-current={index === active}
            disabled={switchTo === null}
            onClick={() => void go(index)}
          >
            {index}
          </button>
        ))}
      </fieldset>
      <p className="muted" role="status">
        {switchTo === null
          ? "The workspaces can be seen but not changed."
          : failed
            ? "The workspace did not change."
            : "Arrow keys choose, Enter switches."}
      </p>
    </Dialog>
  );
}

function WorkspaceSwitcher() {
  const glint = useGlint();
  const workspaces = useWorkspaces();
  const nothing = !("value" in workspaces) && workspaces.state !== "loading";
  // Without workspaces there is nothing to show, so an empty surface must not
  // stay over the desktop and hold the keyboard.
  useEffect(() => {
    if (!nothing) return;
    const leave = () => {
      if (document.visibilityState === "visible") void glint.surfaces.close(ID);
    };
    leave();
    document.addEventListener("visibilitychange", leave);
    return () => document.removeEventListener("visibilitychange", leave);
  }, [nothing, glint]);
  if (!("value" in workspaces)) return null;
  return (
    <Switcher
      {...workspaces.value}
      switchTo={workspaces.state === "ready" ? workspaces.switchTo : null}
    />
  );
}

show(<WorkspaceSwitcher />);
