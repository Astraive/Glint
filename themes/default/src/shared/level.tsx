import { useGlint } from "@glint/sdk/react";
import { type ReactNode, useEffect, useState } from "react";
import { Dial } from "./dial.tsx";
import { Sign, type State } from "./signs.tsx";
import "./level.css";

/** How long a level stays, as the catalog of surfaces has it. */
const SHOWN_MS = 1500;

/** The channel on which a surface says that it changed a level. */
export const LEVEL_CHANNEL = "level";
export type Level = "volume" | "brightness";

/**
 * A level that shows for a moment after somebody changed it in Glint. For the
 * keys of the keyboard, Windows, macOS and the large Linux desktops show their
 * own display, and a second one on top would say the same twice. So a change
 * that did not come from Glint shows nothing here.
 */
export function LevelDisplay({
  level,
  label,
  reading,
}: {
  readonly level: Level;
  readonly label: string;
  /** `null` while the system does not offer the reading. */
  readonly reading: {
    readonly percent: number;
    readonly text: ReactNode;
    /** Set when `text` names a state and no level. */
    readonly state?: State;
  } | null;
}) {
  const glint = useGlint();
  // Counts the changes, so that each one starts the time again.
  const [change, setChange] = useState(0);
  const [shown, setShown] = useState(false);
  const usable = reading !== null;

  useEffect(() => {
    let live = true;
    let first = true;
    const opened = glint.theme.channels.subscribe(LEVEL_CHANNEL, (value) => {
      // The first value is what somebody changed before this page was there.
      const old = first;
      first = false;
      if (live && !old && value.ok && value.value === level) setChange((count) => count + 1);
    });
    return () => {
      live = false;
      void opened.then((result) => result.ok && result.value.unsubscribe());
    };
  }, [glint, level]);

  useEffect(() => {
    if (change === 0 || !usable) return;
    const id = `${level}-osd` as const;
    setShown(true);
    void glint.surfaces.show(id);
    const timer = setTimeout(() => {
      setShown(false);
      void glint.surfaces.close(id);
    }, SHOWN_MS);
    return () => clearTimeout(timer);
  }, [change, usable, glint, level]);

  return (
    <main className="osd" aria-label={label}>
      {shown && reading && (
        <div className="osd-plate">
          <Dial percent={reading.percent}>
            {reading.state ? (
              <span className="osd-state" data-state={reading.state}>
                <Sign state={reading.state} />
                {reading.text}
              </span>
            ) : (
              reading.text
            )}
          </Dial>
          <span>{label}</span>
        </div>
      )}
    </main>
  );
}
