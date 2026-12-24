// Pieces that several pages share.

import { Button } from "@ui-sdk/react/button";
import { problemText } from "./installed/words.ts";
import type { StateView } from "./states.ts";
import type { StatusRow } from "./status.ts";
import type { Notice } from "./store.ts";

export function Rows({ rows }: { rows: StatusRow[] }) {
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

/** Writes the redacted diagnostics to the downloads folder. */
export function SaveReport({ onSave }: { onSave: () => Promise<void> }) {
  return (
    <Button className="button quiet" onClick={onSave} pendingAnnouncement="Saving the report">
      Save a report
    </Button>
  );
}

/** One state that needs an explanation (MGR-010). */
export function StatePlate({ state, onSave }: { state: StateView; onSave: () => Promise<void> }) {
  return (
    <section className="plate section state" aria-label={state.title}>
      <h3>{state.title}</h3>
      <ul>
        {state.facts.map((fact) => (
          <li key={fact}>{fact}</li>
        ))}
      </ul>
      <p>
        <code>{state.code}</code>
      </p>
      <div className="section-actions">
        <SaveReport onSave={onSave} />
      </div>
    </section>
  );
}

function NoticePlate({ notice, onSave }: { notice: Notice; onSave?: () => Promise<void> }) {
  return (
    <div className="plate notice" data-kind={notice.kind}>
      <p>{notice.text}</p>
      {notice.kind === "failed" && (
        <p className="notice-detail">
          {problemText(notice.problem)} <code>{notice.problem.code}</code>
        </p>
      )}
      {notice.kind === "failed" && notice.facts && (
        <>
          {notice.facts.length > 0 && <p className="notice-detail">{notice.facts.join(" ")}</p>}
          {onSave && (
            <div className="section-actions">
              <SaveReport onSave={onSave} />
            </div>
          )}
        </>
      )}
    </div>
  );
}

/** Announces what came of the last action. `onSave`: saves a report where a failure offers one. */
export function Notices({ notice, onSave }: { notice: Notice | null; onSave?: () => Promise<void> }) {
  return (
    <div className="notices" aria-live="polite">
      {notice && <NoticePlate notice={notice} onSave={onSave} key={notice.text} />}
    </div>
  );
}

/** A state in words, with the mark whose shape says the same. */
export function ToneText({ tone, text }: { tone: "ok" | "attention" | "down"; text: string }) {
  return (
    <span className="tone" data-tone={tone}>
      <span className="tone-mark" aria-hidden="true" />
      {text}
    </span>
  );
}
