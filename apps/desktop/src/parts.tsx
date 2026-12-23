// Pieces that several pages share.

import { problemText } from "./installed/words.ts";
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

function NoticePlate({ notice }: { notice: Notice }) {
  return (
    <div className="plate notice" data-kind={notice.kind}>
      <p>{notice.text}</p>
      {notice.kind === "failed" && (
        <p className="notice-detail">
          {problemText(notice.problem)} <code>{notice.problem.code}</code>
        </p>
      )}
    </div>
  );
}

/** Announces what came of the last action. */
export function Notices({ notice }: { notice: Notice | null }) {
  return (
    <div className="notices" aria-live="polite">
      {notice && <NoticePlate notice={notice} key={notice.text} />}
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
