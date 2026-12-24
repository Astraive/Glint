import {
  useAudio,
  useBrightness,
  useCapabilities,
  useGlint,
  useWorkspaces,
} from "@glint/sdk/react";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { Dialog } from "../shared/dialog.tsx";
import { Search } from "../shared/icons.tsx";
import { type Level, LEVEL_CHANNEL } from "../shared/level.tsx";
import { show } from "../shared/page.tsx";
import "./launcher.css";

interface Action {
  readonly title: string;
  readonly hint: string;
  readonly run: () => Promise<{ readonly ok: boolean }>;
}

/** The other surfaces that a computer may or may not be able to show. */
const MORE = [
  { id: "calendar", needs: "surface.calendar", title: "Open calendar" },
  { id: "workspace-switcher", needs: "surface.workspace-switcher", title: "Show workspaces" },
  { id: "power-menu", needs: "surface.power-menu", title: "Sleep, restart or shut down…" },
] as const;

const STEP = 10;
const step = (percent: number, by: number) => Math.min(100, Math.max(0, percent + by));

/** Only what works now is offered. */
function useActions(): readonly Action[] {
  const glint = useGlint();
  const audio = useAudio();
  const brightness = useBrightness();
  const offered = useCapabilities(...MORE.map(({ needs }) => needs));
  const workspaces = useWorkspaces();
  const actions: Action[] = [
    {
      title: "Open control center",
      hint: "Glint",
      run: () => glint.surfaces.toggle("control-center"),
    },
    { title: "Hide or show the panel", hint: "Glint", run: () => glint.surfaces.toggle("panel") },
  ];
  for (const { id, needs, title } of MORE) {
    if (offered.stateOf(needs) !== "ready") continue;
    if (id === "workspace-switcher" && !("value" in workspaces)) continue;
    actions.push({ title, hint: "Glint", run: () => glint.surfaces.toggle(id) });
  }
  // The launcher closes, so the level shows for a moment in its own surface.
  const change = async (level: Level, write: Promise<{ readonly ok: boolean }>) => {
    const result = await write;
    if (result.ok) void glint.theme.channels.publish(LEVEL_CHANNEL, level);
    return result;
  };
  if (audio.state === "ready") {
    const { muted, percent } = audio.value;
    const hint = "Sound";
    actions.push({
      title: muted ? "Turn sound on" : "Mute sound",
      hint,
      run: () => change("volume", audio.setMuted(!muted)),
    });
    for (const [title, by] of [["Louder", STEP], ["Quieter", -STEP]] as const) {
      if (step(percent, by) === percent) continue;
      actions.push({ title, hint, run: () => change("volume", audio.setVolume(step(percent, by))) });
    }
  }
  if (brightness.state === "ready") {
    const { percent } = brightness.value;
    for (const [title, by] of [["Brighter", STEP], ["Darker", -STEP]] as const) {
      if (step(percent, by) === percent) continue;
      actions.push({
        title,
        hint: "Display",
        run: () => change("brightness", brightness.setBrightness(step(percent, by))),
      });
    }
  }
  if (workspaces.state === "ready") {
    const { active, count } = workspaces.value;
    for (let index = 1; index <= count; index++) {
      if (index === active) continue;
      actions.push({
        title: `Go to workspace ${index}`,
        hint: "Workspaces",
        run: () => workspaces.switchTo(index),
      });
    }
  }
  return actions;
}

function Launcher() {
  const glint = useGlint();
  const actions = useActions();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const [failed, setFailed] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = actions.filter(({ title, hint }) =>
    words.every((word) => `${title} ${hint}`.toLowerCase().includes(word)),
  );
  const at = Math.min(selected, found.length - 1);

  const run = async (action: Action | undefined) => {
    if (!action) return;
    const { ok } = await action.run();
    setFailed(!ok);
    if (!ok) return;
    setQuery("");
    setSelected(0);
    void glint.surfaces.close("launcher");
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step !== undefined && found.length > 0) {
      event.preventDefault();
      setSelected((at + step + found.length) % found.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      void run(found[at]);
    }
  };

  return (
    <Dialog id="launcher" label="Launcher" className="launcher">
      <div className="query">
        <Search />
        <input
          ref={input}
          type="text"
          role="combobox"
          aria-label="Search"
          aria-expanded="true"
          aria-controls="results"
          aria-activedescendant={found[at] ? `result-${at}` : undefined}
          aria-autocomplete="list"
          placeholder="Search"
          spellCheck="false"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setSelected(0);
            setFailed(false);
          }}
          onKeyDown={onKeyDown}
        />
      </div>
      <div id="results" role="listbox" aria-label="Results" className="results">
        {found.map((action, index) => (
          // The input keeps the focus and has the keys; a click is for the mouse.
          <div
            key={action.title}
            id={`result-${index}`}
            role="option"
            aria-selected={index === at}
            tabIndex={-1}
            onMouseMove={() => setSelected(index)}
            onClick={() => void run(action)}
            onKeyDown={onKeyDown}
          >
            {action.title}
            <span className="hint">{action.hint}</span>
          </div>
        ))}
      </div>
      <p className="note muted" role="status">
        {failed
          ? "That did not work."
          : found.length === 0
            ? "Nothing found. Glint cannot start apps yet."
            : `${found.length} ${found.length === 1 ? "action" : "actions"}`}
      </p>
    </Dialog>
  );
}

show(<Launcher />);
