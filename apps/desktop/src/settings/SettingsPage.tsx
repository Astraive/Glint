// The Settings page (MGR-009): startup, privacy and diagnostics, sources,
// cache, recovery and debug. It shows what is in effect, says what this
// version does not act on yet, and has a button only for what works.

import { Button } from "@ui-sdk/react/button";
import { type ReactNode, useMemo, useRef, useSyncExternalStore } from "react";
import { type Ask, AskDialog } from "../AskDialog.tsx";
import type { Bridge, DaemonStatus, Result, SystemReport } from "../ipc.ts";
import { useCoreStatus, useSystemReport } from "../live.ts";
import { Notices, Rows } from "../parts.tsx";
import { UNREACHABLE } from "../status.ts";
import { SettingsModel, type SettingsQuestion } from "./model.ts";
import {
  cacheRows,
  debugRows,
  hasInterruptedChange,
  PRIVACY,
  recoveryRows,
  refreshText,
  settingsOf,
  sourceViews,
  startupRows,
} from "./words.ts";

export const QUESTIONS: Record<SettingsQuestion, Omit<Ask, "answers"> & { answer: string }> = {
  stop: {
    title: "Stop Glint?",
    description:
      "Everything Glint shows closes. Your taskbar, windows and system settings stay as they are, and your themes stay installed. Start glint-daemon to have it back.",
    answer: "Stop Glint",
  },
  "safe-mode": {
    title: "Turn on safe mode?",
    description: "Glint shows only the theme that comes with it. Your profiles keep their themes; use one of them to leave safe mode.",
    answer: "Turn on",
  },
  recover: {
    title: "Undo the interrupted change?",
    description: "Glint puts back the system settings that a cut-off theme change may have changed, as far as it can, and tells you what is left.",
    answer: "Undo it",
  },
};

function Section({ title, children, actions }: { title: string; children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="plate section">
      <h3>{title}</h3>
      {children}
      {actions && <div className="section-actions">{actions}</div>}
    </div>
  );
}

export interface SettingsViewProps {
  status: DaemonStatus | null;
  system: Result<SystemReport> | null;
  model: SettingsModel;
  onAsk: (question: SettingsQuestion, opener: HTMLElement) => void;
  onWelcome: () => void;
}

export function SettingsView({ status, system, model, onAsk, onWelcome }: SettingsViewProps) {
  const settings = settingsOf(status);
  const connected = status?.state === "connected";
  const unknown =
    status === null
      ? "Asking the core..."
      : status.state === "unreachable"
        ? `Not known: ${UNREACHABLE[status.problem.category].headline.toLowerCase()}.`
        : "Not known: this core does not say.";
  const report = system?.ok ? system.value : null;
  const unread = system === null ? "Reading..." : system.ok ? null : `Not known: ${system.problem.message} (${system.problem.code}).`;

  const asking = (question: SettingsQuestion, text: string, disabled = false) => (
    <Button className="button quiet" disabled={disabled} onClick={(event) => onAsk(question, event.currentTarget)}>
      {text}
    </Button>
  );

  return (
    <>
      <Section title="Startup" actions={asking("stop", "Stop Glint", !connected)}>
        <Rows rows={startupRows(status)} />
      </Section>
      <Section
        title="Privacy and diagnostics"
        actions={
          <Button className="button quiet" onClick={() => model.saveReport()} pendingAnnouncement="Saving the report">
            Save a report
          </Button>
        }
      >
        <Rows
          rows={[
            { label: "Usage data", value: PRIVACY.usage },
            { label: "Diagnostics", value: PRIVACY.report },
          ]}
        />
        {report && (
          <details>
            <summary>What a report says</summary>
            <pre>{JSON.stringify(report.report, null, 2)}</pre>
          </details>
        )}
      </Section>
      <Section title="Sources">
        {settings ? (
          <>
            <ul className="facts" aria-label="Theme sources">
              {sourceViews(settings).map(({ name, about, url }) => (
                <li key={name}>
                  <strong>{name}</strong>
                  <span>{about}</span>
                  <code>{url}</code>
                </li>
              ))}
            </ul>
            <Rows rows={[{ label: "Set to refresh", value: refreshText(settings) }]} />
          </>
        ) : (
          <p>{unknown}</p>
        )}
        <p>This version of Glint reads no source yet, whatever is set. Themes come from files on this computer.</p>
      </Section>
      <Section title="Cache">{report ? <Rows rows={cacheRows(report)} /> : <p>{unread}</p>}</Section>
      <Section
        title="Recovery"
        actions={
          <>
            {asking("recover", "Undo interrupted change", !connected || report === null || !hasInterruptedChange(report.report))}
            {asking("safe-mode", "Safe mode", !connected)}
          </>
        }
      >
        {report ? <Rows rows={recoveryRows(report.report, status)} /> : <p>{unread}</p>}
      </Section>
      <Section
        title="Debug"
        actions={
          <Button className="button quiet" onClick={onWelcome}>
            Show the welcome page
          </Button>
        }
      >
        {report ? <Rows rows={debugRows(report.report, status)} /> : <p>{unread}</p>}
      </Section>
    </>
  );
}

export interface SettingsPageProps {
  bridge: Bridge;
  onWelcome: () => void;
}

export function SettingsPage({ bridge, onWelcome }: SettingsPageProps) {
  const [status, refreshStatus] = useCoreStatus(bridge);
  const [system, refreshSystem] = useSystemReport(bridge);
  const model = useMemo(() => new SettingsModel(bridge), [bridge]);
  const { question, notice } = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  const refresh = async () => {
    await Promise.all([refreshStatus(), refreshSystem()]);
  };
  const texts = question === null ? null : QUESTIONS[question];

  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1>Settings</h1>
        <Button className="button" onClick={refresh} pendingAnnouncement="Reading the settings">
          Check again
        </Button>
      </header>
      <section className="status">
        <h2 className="headline" ref={heading} tabIndex={-1}>
          Nothing leaves this computer
        </h2>
        <p className="lead">
          These settings are in effect now. To change one, edit config.toml in Glint's configuration folder; the core reads it when it
          starts.
        </p>
        <Notices notice={notice} />
        <SettingsView
          status={status}
          system={system}
          model={model}
          onWelcome={onWelcome}
          onAsk={(next, element) => {
            opener.current = element;
            model.ask(next);
          }}
        />
      </section>
      <AskDialog
        ask={
          texts && {
            ...texts,
            answers: [
              {
                text: texts.answer,
                act: async () => {
                  await model.confirm();
                  await refresh();
                },
              },
            ],
          }
        }
        onDismiss={() => model.dismiss()}
        // The button may be off by now; the heading is always there.
        finalFocus={() => (opener.current?.isConnected && !opener.current.matches(":disabled") ? opener.current : heading.current)}
      />
    </div>
  );
}
