// The manager shell: navigation for every app area, the Home status page fed
// by the core over IPC, the Installed page, and the colour scheme and motion
// switches, floating over the living backdrop. UI SDK supplies the behaviour (per-component
// imports only); brand.css and app.css supply the look.

import type { ColorSchemeValue } from "@ui-sdk/core";
import { Button } from "@ui-sdk/react/button";
import { Preferences, usePreference } from "@ui-sdk/react/preferences";
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import { Tabs, TabsIndicator, TabsList, TabsPanel, TabsTab, TabsTabIcon } from "@ui-sdk/react/tabs";
import { Toggle } from "@ui-sdk/react/toggle";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { AreaMark } from "./AreaMark.tsx";
import { Backdrop } from "./backdrop/Backdrop.tsx";
import { InstalledPage } from "./installed/InstalledPage.tsx";
import { InstalledModel, type InstalledState } from "./installed/model.ts";
import type { Bridge, DaemonStatus } from "./ipc.ts";
import { AREAS, type Area } from "./pages.ts";
import { colorScheme, motion } from "./preferences.ts";
import { describeStatus, type StatusRow, type StatusView, type Tone } from "./status.ts";

/** How often Home asks the core again while it is shown. */
export const REFRESH_MS = 5000;

const CHECKING: Omit<StatusView, "tone"> & { tone: "pending" } = {
  tone: "pending",
  headline: "Checking the daemon...",
  detail: "Asking the Glint core for its state over local IPC.",
  vitals: [],
  rows: [],
  warnings: [],
};

function Rows({ rows }: { rows: StatusRow[] }) {
  return (
    <dl className="rows">
      {rows.map((row) => (
        <div key={row.label}>
          <dt>{row.label}</dt>
          <dd>{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

function StatusPanel({ status }: { status: DaemonStatus | null }) {
  const view = status === null ? CHECKING : describeStatus(status);
  const large = new Set(view.vitals.map((vital) => vital.label));
  const rows = view.rows.filter((row) => !large.has(row.label));
  return (
    <section className="status" data-tone={view.tone} aria-live="polite">
      <h2 className="headline">{view.headline}</h2>
      <p className="lead">
        <span className="tone-mark" aria-hidden="true" />
        {view.detail}
      </p>
      {view.vitals.length > 0 && (
        <dl className="vitals">
          {view.vitals.map((vital) => (
            <div key={vital.label}>
              <dt>{vital.label}</dt>
              <dd>
                <strong>{vital.value}</strong>
                <span>{vital.note}</span>
              </dd>
            </div>
          ))}
        </dl>
      )}
      {rows.length > 0 && (
        <div className="plate">
          <Rows rows={rows} />
          {view.warnings.length > 0 && (
            <div className="warnings">
              <h3>Warnings</h3>
              <ul>
                {view.warnings.map((warning) => (
                  <li key={`${warning.code}:${warning.message}`}>
                    <code>{warning.code}</code> {warning.message}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </section>
  );
}

interface HomeProps {
  bridge: Bridge;
  initialStatus: DaemonStatus | null;
  /** Told the tone of every answer, so the backdrop can follow it. */
  onTone: (tone: Tone) => void;
}

function Home({ bridge, initialStatus, onTone }: HomeProps) {
  const [status, setStatus] = useState<DaemonStatus | null>(initialStatus);

  useEffect(() => {
    if (status !== null) onTone(describeStatus(status).tone);
  }, [status, onTone]);

  const refresh = useCallback(async () => {
    setStatus(await bridge.status());
  }, [bridge]);

  useEffect(() => {
    let live = true;
    const tick = async () => {
      const next = await bridge.status();
      if (live) setStatus(next);
    };
    void tick();
    const timer = setInterval(() => void tick(), REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [bridge]);

  return (
    <div className="stage home">
      <header className="page-header">
        <h1>Home</h1>
        <Button className="button" onClick={refresh} pendingAnnouncement="Checking the daemon">
          Check again
        </Button>
      </header>
      <StatusPanel status={status} />
    </div>
  );
}

function Planned({ area }: { area: Area }) {
  return (
    <div className="stage">
      <h1 className="headline area-title">{area.title}</h1>
      <p className="lead">{area.summary}</p>
      <section className="plate planned">
        <h2>Not built yet</h2>
        <p>
          This page arrives with <strong>{area.owner}</strong>. The manager shows nothing here until then.
        </p>
      </section>
    </div>
  );
}

function SchemeSwitch() {
  const { value } = usePreference(colorScheme);
  return (
    <SegmentedControl<ColorSchemeValue>
      className="scheme"
      aria-label="Colour scheme"
      value={value}
      onValueChange={(next) => {
        if (next) colorScheme.set(next);
      }}
    >
      <SegmentedControlIndicator className="scheme-indicator" />
      <SegmentedControlItem value="system">System</SegmentedControlItem>
      <SegmentedControlItem value="light">Light</SegmentedControlItem>
      <SegmentedControlItem value="dark">Dark</SegmentedControlItem>
    </SegmentedControl>
  );
}

function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    const query = matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return reduced;
}

function MotionSwitch() {
  const { value } = usePreference(motion);
  const reduced = useReducedMotion();
  const on = value === "on" && !reduced;
  return (
    <Toggle
      className="motion-switch"
      pressed={on}
      disabled={reduced}
      onPressedChange={(pressed) => motion.set(pressed ? "on" : "off")}
    >
      Motion <span aria-hidden={!reduced}>{reduced ? "off in system settings" : on ? "on" : "off"}</span>
    </Toggle>
  );
}

export interface AppProps {
  bridge: Bridge;
  /** Status to show before the first answer (tests); null shows "checking". */
  initialStatus?: DaemonStatus | null;
  /** Area and Installed state to start with (tests). */
  initialArea?: string;
  initialInstalled?: Partial<InstalledState>;
}

export function App({ bridge, initialStatus = null, initialArea = "home", initialInstalled }: AppProps) {
  const [area, setArea] = useState(initialArea);
  const [installed] = useState(() => new InstalledModel(bridge, initialInstalled));
  const { dragging, reading, question } = useSyncExternalStore(installed.subscribe, installed.snapshot, installed.snapshot);
  const [tone, setTone] = useState<Tone | "pending">("pending");
  const scheme = usePreference(colorScheme);
  const moving = usePreference(motion).value === "on";

  useEffect(
    () =>
      bridge.watchFiles((event) => {
        // A file brings its page along, whatever the user was looking at.
        if (event.kind === "offered") setArea("installed");
        installed.onFiles(event);
      }),
    [bridge, installed],
  );

  return (
    <Preferences preferences={[colorScheme, motion]}>
      <Backdrop
        area={area}
        tone={tone}
        light={scheme.resolved === "light"}
        motion={moving}
        receiving={dragging || reading !== null || question?.kind === "install"}
      />
      <Tabs
        className="shell"
        value={area}
        onValueChange={(next: string | null) => {
          if (next !== null) setArea(next);
        }}
        orientation="vertical"
      >
        <nav className="sidebar" aria-label="Glint manager">
          <div className="wordmark">Glint</div>
          <TabsList className="nav" aria-label="Sections">
            <TabsIndicator className="nav-indicator" />
            {AREAS.map(({ id, title }) => (
              <TabsTab className="nav-item" key={id} value={id}>
                <TabsTabIcon className="nav-mark">
                  <AreaMark area={id} />
                </TabsTabIcon>
                {title}
              </TabsTab>
            ))}
          </TabsList>
          <div className="switches">
            <SchemeSwitch />
            <MotionSwitch />
          </div>
        </nav>
        <main className="pages">
          {AREAS.map((entry) => (
            <TabsPanel className="page" key={entry.id} value={entry.id}>
              {entry.id === "home" ? (
                <Home bridge={bridge} initialStatus={initialStatus} onTone={setTone} />
              ) : entry.id === "installed" ? (
                <InstalledPage model={installed} />
              ) : (
                <Planned area={entry} />
              )}
            </TabsPanel>
          ))}
        </main>
      </Tabs>
      {dragging && area !== "installed" && <p className="plate drop-note">Drop the file to see what is in it</p>}
    </Preferences>
  );
}
