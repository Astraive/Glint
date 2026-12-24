// The manager shell: navigation for every app area, the Home status page fed
// by the core over IPC with the welcome page in its place at first, the other
// pages, and the colour scheme and motion switches, floating over the living
// backdrop. UI SDK supplies the behaviour (per-component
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
import { type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { AreaMark } from "./AreaMark.tsx";
import { Backdrop } from "./backdrop/Backdrop.tsx";
import { CustomizePage } from "./customize/CustomizePage.tsx";
import { CustomizeModel } from "./customize/model.ts";
import { DiscoverPage } from "./discover/DiscoverPage.tsx";
import { DiscoverModel, type DiscoverState } from "./discover/model.ts";
import { InstalledPage } from "./installed/InstalledPage.tsx";
import { InstalledModel, type InstalledState } from "./installed/model.ts";
import { IntegrationsPage } from "./integrations/IntegrationsPage.tsx";
import type { Bridge, DaemonStatus } from "./ipc.ts";
import { useCoreStatus } from "./live.ts";
import { AREAS, type Area } from "./pages.ts";
import { Notices, Rows, StatePlate } from "./parts.tsx";
import { colorScheme, motion, welcome } from "./preferences.ts";
import { PreviewPage } from "./preview/PreviewPage.tsx";
import { SettingsPage } from "./settings/SettingsPage.tsx";
import { crashState } from "./states.ts";
import { describeStatus, type StatusView, type Tone } from "./status.ts";
import { type Notice, reportNotice } from "./store.ts";
import { WelcomePage } from "./welcome/WelcomePage.tsx";

const CHECKING: Omit<StatusView, "tone"> & { tone: "pending" } = {
  tone: "pending",
  headline: "Checking the daemon...",
  detail: "Asking the Glint core for its state over local IPC.",
  vitals: [],
  rows: [],
  warnings: [],
};

function StatusPanel({ status, children }: { status: DaemonStatus | null; children?: ReactNode }) {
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
      {children}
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
  const [status, refresh] = useCoreStatus(bridge, initialStatus);
  const [notice, setNotice] = useState<Notice | null>(null);
  const crash = status?.state === "connected" ? crashState(status.snapshot) : null;

  useEffect(() => {
    if (status !== null) onTone(describeStatus(status).tone);
  }, [status, onTone]);

  return (
    <div className="stage home">
      <header className="page-header">
        <h1 tabIndex={-1}>Home</h1>
        <Button className="button" onClick={refresh} pendingAnnouncement="Checking the daemon">
          Check again
        </Button>
      </header>
      <StatusPanel status={status}>
        {crash && <StatePlate state={crash} onSave={async () => setNotice(reportNotice(await bridge.saveReport()))} />}
        <Notices notice={notice} />
      </StatusPanel>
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
  /** Area and page states to start with (tests). */
  initialArea?: string;
  initialInstalled?: Partial<InstalledState>;
  initialDiscover?: Partial<DiscoverState>;
  /** Whether the welcome page is due; the saved preference when left out. */
  firstRun?: boolean;
}

export function App({ bridge, initialStatus = null, initialArea = "home", initialInstalled, initialDiscover, firstRun }: AppProps) {
  const [area, setArea] = useState(initialArea);
  const [installed] = useState(() => new InstalledModel(bridge, initialInstalled));
  // A file from another page is reviewed on Installed, where it ends up.
  const [discover] = useState(
    () =>
      new DiscoverModel(
        bridge,
        (offer) => {
          setArea("installed");
          installed.onFiles({ kind: "offered", files: [offer] });
        },
        initialDiscover,
      ),
  );
  // Up here, so that a draft survives a look at another page.
  const [customize] = useState(() => new CustomizeModel(bridge));
  const { dragging, reading, question, aside } = useSyncExternalStore(installed.subscribe, installed.snapshot, installed.snapshot);
  const [tone, setTone] = useState<Tone | "pending">("pending");
  const scheme = usePreference(colorScheme);
  const moving = usePreference(motion).value === "on";
  const welcomed = usePreference(welcome).value === "seen";
  const newHere = firstRun ?? !welcomed;
  const pages = useRef<HTMLElement>(null);
  // Counts the times a button on one page led to another one.
  const [arrivals, setArrivals] = useState(0);

  // That button is gone, so the new page is read from its heading.
  useEffect(() => {
    if (arrivals > 0) pages.current?.querySelector<HTMLElement>(".page:not([hidden]) h1")?.focus();
  }, [arrivals]);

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
    <Preferences preferences={[colorScheme, motion, welcome]}>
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
        <main className="pages" ref={pages}>
          {AREAS.map((entry) => (
            <TabsPanel className="page" key={entry.id} value={entry.id}>
              {entry.id === "home" && newHere ? (
                <WelcomePage
                  bridge={bridge}
                  onTone={setTone}
                  onDone={() => {
                    welcome.set("seen");
                    setArrivals((count) => count + 1);
                  }}
                />
              ) : entry.id === "home" ? (
                <Home bridge={bridge} initialStatus={initialStatus} onTone={setTone} />
              ) : entry.id === "discover" ? (
                <DiscoverPage
                  model={discover}
                  bridge={bridge}
                  onChoose={(file) => {
                    setArea("installed");
                    void installed.choose(file);
                  }}
                  onRefuse={(name) => {
                    setArea("installed");
                    setArrivals((count) => count + 1);
                    installed.refuse(name);
                  }}
                />
              ) : entry.id === "installed" ? (
                <InstalledPage
                  model={installed}
                  onCompare={() => {
                    setArea("preview");
                    setArrivals((count) => count + 1);
                  }}
                />
              ) : entry.id === "customize" ? (
                <CustomizePage model={customize} />
              ) : entry.id === "preview" ? (
                <PreviewPage
                  bridge={bridge}
                  comparison={aside && question?.kind === "update" && question.offer !== null ? { digest: question.digest, offer: question.offer } : null}
                  onReturn={() => setArea("installed")}
                />
              ) : entry.id === "integrations" ? (
                <IntegrationsPage bridge={bridge} />
              ) : entry.id === "settings" ? (
                <SettingsPage
                  bridge={bridge}
                  onWelcome={() => {
                    welcome.set("new");
                    setArea("home");
                    setArrivals((count) => count + 1);
                  }}
                />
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
