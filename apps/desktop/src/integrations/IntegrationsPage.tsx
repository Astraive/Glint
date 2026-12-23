// The Integrations page (MGR-009): what the system offers, what the theme in
// use makes of it and which permissions it asks for, and how the adapter is.
// Everything is read from the core; without one nothing is claimed.

import { Button } from "@ui-sdk/react/button";
import type { Bridge, DaemonStatus, Result, SystemReport } from "../ipc.ts";
import { useCoreStatus, useSystemReport } from "../live.ts";
import { Rows, ToneText } from "../parts.tsx";
import { UNREACHABLE } from "../status.ts";
import { adapterRows, adapterText, type Feature, features, permissionRows, surfaceViews } from "./words.ts";

function FeatureList({ items }: { items: Feature[] }) {
  return (
    <ul className="facts">
      {items.map(({ id, summary, tone, state, changesSystem }) => (
        <li key={id}>
          <strong>{summary}</strong>
          <ToneText tone={tone} text={changesSystem ? `${state}. Changes a system setting.` : state} />
          <code>{id}</code>
        </li>
      ))}
    </ul>
  );
}

export interface IntegrationsViewProps {
  status: DaemonStatus | null;
  system: Result<SystemReport> | null;
}

export function IntegrationsView({ status, system }: IntegrationsViewProps) {
  if (status === null) {
    return (
      <section className="status">
        <h2 className="headline">Asking the core...</h2>
      </section>
    );
  }
  if (status.state === "unreachable") {
    const { headline, detail } = UNREACHABLE[status.problem.category];
    return (
      <section className="status" aria-live="polite">
        <h2 className="headline">{headline}</h2>
        <p className="lead">{detail} What your system offers is not known until then.</p>
        <div className="plate">
          <Rows rows={[{ label: "Error code", value: status.problem.code }]} />
        </div>
      </section>
    );
  }
  const { snapshot } = status;
  const { capabilities, theme } = snapshot;
  if (capabilities === null) {
    return (
      <section className="status">
        <h2 className="headline">Not known yet</h2>
        <p className="lead">The core is {snapshot.lifecycle} and has not asked the system what it offers.</p>
      </section>
    );
  }
  const { headline, lead } = adapterText(capabilities);
  const { offered, missing } = features(capabilities);
  const surfaces = theme ? surfaceViews(theme) : [];
  const permissions = theme ? permissionRows(theme) : [];
  return (
    <section className="status">
      <h2 className="headline">{headline}</h2>
      <p className="lead">{lead}</p>
      {theme && (
        <div className="plate section">
          <h3>
            {theme.theme_id} {theme.version} on this system
          </h3>
          {surfaces.length === 0 ? (
            <p>The theme in use has no surfaces.</p>
          ) : (
            <ul className="facts" aria-label="Surfaces">
              {surfaces.map(({ id, name, tone, text }) => (
                <li key={id}>
                  <strong>{name}</strong>
                  <ToneText tone={tone} text={text} />
                </li>
              ))}
            </ul>
          )}
          <h3>Permissions it asks for</h3>
          {permissions.length === 0 ? (
            <p>None.</p>
          ) : (
            <ul className="facts" aria-label="Permissions">
              {permissions.map(({ id, summary, granted, surfaces: asking }) => (
                <li key={id}>
                  <strong>{summary}</strong>
                  <ToneText tone={granted ? "ok" : "down"} text={`${granted ? "Granted" : "Not granted"}. For: ${asking.join(", ")}.`} />
                  <code>{id}</code>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      <div className="plate section">
        <h3>System features</h3>
        {offered.length === 0 ? <p>Your system offers none of them to Glint.</p> : <FeatureList items={offered} />}
        {missing.length > 0 && (
          <details>
            <summary>{missing.length} features that are not offered here</summary>
            <FeatureList items={missing} />
          </details>
        )}
      </div>
      <div className="plate section">
        <h3>Adapter</h3>
        <Rows rows={adapterRows(snapshot, system?.ok ? system.value.report : null)} />
      </div>
    </section>
  );
}

export function IntegrationsPage({ bridge }: { bridge: Bridge }) {
  const [status, refreshStatus] = useCoreStatus(bridge);
  const [system, refreshSystem] = useSystemReport(bridge);
  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1>Integrations</h1>
        <Button
          className="button"
          pendingAnnouncement="Asking the core"
          onClick={async () => {
            await Promise.all([refreshStatus(), refreshSystem()]);
          }}
        >
          Check again
        </Button>
      </header>
      <IntegrationsView status={status} system={system} />
    </div>
  );
}
