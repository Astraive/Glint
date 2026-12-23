// The first page a new user sees (MGR-011): what Glint found on this
// computer, the theme that is already there, which of its surfaces work, and
// what closing or stopping Glint does. Everything is read here and now;
// nothing needs a network.

import { Button } from "@ui-sdk/react/button";
import { useEffect } from "react";
import { surfaceViews } from "../integrations/words.ts";
import type { Bridge, DaemonStatus, Result, SystemReport, ThemeSummary } from "../ipc.ts";
import { useCoreStatus, useSystemReport } from "../live.ts";
import { ToneText } from "../parts.tsx";
import { describeStatus, type Tone, UNREACHABLE } from "../status.ts";
import { doctorText, GOOD_TO_KNOW, welcomeVitals } from "./words.ts";

function ThemeSection({ theme, doctor }: { theme: ThemeSummary; doctor: string | null }) {
  return (
    <div className="plate section">
      <h3>
        {theme.theme_id} {theme.version} is your theme
      </h3>
      <p>
        {theme.origin === "bundled-default"
          ? "It comes with Glint, so it is here without a network."
          : "It is installed on this computer and works without a network."}
      </p>
      <ul className="facts" aria-label="Its surfaces">
        {surfaceViews(theme).map(({ id, name, tone, text }) => (
          <li key={id}>
            <strong>{name}</strong>
            <ToneText tone={tone} text={text} />
          </li>
        ))}
      </ul>
      {doctor && (
        <p>
          <code>glint doctor</code> says: {doctor}.
        </p>
      )}
    </div>
  );
}

export interface WelcomeViewProps {
  status: DaemonStatus | null;
  system: Result<SystemReport> | null;
  onDone: () => void;
}

export function WelcomeView({ status, system, onDone }: WelcomeViewProps) {
  if (status === null || system === null) {
    return (
      <section className="status">
        <h2 className="headline">Looking around...</h2>
        <p className="lead">Glint is finding out what your computer offers.</p>
      </section>
    );
  }
  const down = status.state === "unreachable" ? UNREACHABLE[status.problem.category] : null;
  const theme = status.state === "connected" ? status.snapshot.theme : null;
  return (
    <section className="status" aria-live="polite">
      <h2 className="headline">{down ? "One step left" : "Ready, offline"}</h2>
      <p className="lead">
        {down
          ? `${down.headline}. ${down.detail}`
          : "This is what Glint found on your computer just now. Nothing was downloaded and nothing was sent."}
      </p>
      {system.ok ? (
        <dl className="vitals">
          {welcomeVitals(status, system.value).map((vital) => (
            <div key={vital.label}>
              <dt>{vital.label}</dt>
              <dd>
                <strong>{vital.value}</strong>
                <span>{vital.note}</span>
              </dd>
            </div>
          ))}
        </dl>
      ) : (
        <p className="lead">
          Your computer could not be read: {system.problem.message} <code>{system.problem.code}</code>
        </p>
      )}
      {theme && <ThemeSection theme={theme} doctor={system.ok ? doctorText(system.value.report) : null} />}
      <div className="plate section">
        <h3>Good to know</h3>
        <ul>
          {GOOD_TO_KNOW.map((text) => (
            <li key={text}>{text}</li>
          ))}
        </ul>
        <div className="section-actions">
          <Button className="button metal" onClick={onDone}>
            {down ? "Continue without it" : "Start"}
          </Button>
        </div>
      </div>
    </section>
  );
}

export interface WelcomePageProps {
  bridge: Bridge;
  onDone: () => void;
  /** Told the tone of every answer, so the backdrop can follow it. */
  onTone: (tone: Tone) => void;
}

export function WelcomePage({ bridge, onDone, onTone }: WelcomePageProps) {
  const [status, refreshStatus] = useCoreStatus(bridge);
  const [system, refreshSystem] = useSystemReport(bridge);

  useEffect(() => {
    if (status !== null) onTone(describeStatus(status).tone);
  }, [status, onTone]);

  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1 tabIndex={-1}>Welcome to Glint</h1>
        <Button
          className="button"
          pendingAnnouncement="Looking again"
          onClick={async () => {
            await Promise.all([refreshStatus(), refreshSystem()]);
          }}
        >
          Look again
        </Button>
      </header>
      <WelcomeView status={status} system={system} onDone={onDone} />
    </div>
  );
}
