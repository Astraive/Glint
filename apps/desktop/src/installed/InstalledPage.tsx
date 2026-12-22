// The Installed page: every installed theme with where it came from, its
// version and who uses it; pin, export, remove and use; and the way in for a
// .glint file. The stack behind it lifts apart while a file is on its way.

import { Button } from "@ui-sdk/react/button";
import { FileInput, FileInputTrigger } from "@ui-sdk/react/file-input";
import { Toggle } from "@ui-sdk/react/toggle";
import { useEffect, useRef, useSyncExternalStore } from "react";
import type { InstalledTheme } from "../ipc.ts";
import { UNREACHABLE } from "../status.ts";
import type { InstalledModel, InstalledState, Notice } from "./model.ts";
import { QuestionDialog } from "./QuestionDialog.tsx";
import { dateText, originText, problemText, usageOf } from "./words.ts";

/** The chosen file moves on to the review at once, so the input holds none. */
const NO_FILES: File[] = [];

const USE_TONES = { active: "ok", used: "attention", unused: "down" } as const;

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

interface ThemeRowProps {
  theme: InstalledTheme;
  activeDigest: string | undefined;
  model: InstalledModel;
  onAsk: (opener: HTMLElement) => void;
}

function ThemeRow({ theme, activeDigest, model, onAsk }: ThemeRowProps) {
  const { use, text } = usageOf(theme, activeDigest);
  const name = `${theme.id} ${theme.version}`;
  return (
    <li className="theme" data-use={use}>
      <div className="theme-about">
        <h3>{theme.id}</h3>
        <p>
          {theme.version}, {originText(theme)}, installed {dateText(theme.installed_at)}
        </p>
        <p className="theme-use" data-tone={USE_TONES[use]}>
          <span className="tone-mark" aria-hidden="true" />
          {text}
        </p>
      </div>
      <div className="theme-actions">
        <Button
          className="button quiet"
          aria-label={`Use ${name}`}
          disabled={use === "active"}
          onClick={(event) => {
            onAsk(event.currentTarget);
            return model.askUse(theme);
          }}
        >
          Use
        </Button>
        <Toggle
          className="button quiet"
          aria-label={`Pin ${name}`}
          pressed={theme.pinned ?? false}
          onPressedChange={(pinned) => void model.pin(theme, pinned)}
        >
          {theme.pinned ? "Pinned" : "Pin"}
        </Toggle>
        <Button className="button quiet" aria-label={`Export ${name}`} onClick={() => model.exportTheme(theme)}>
          Export
        </Button>
        <Button
          className="button quiet"
          aria-label={`Remove ${name}`}
          onClick={(event) => {
            onAsk(event.currentTarget);
            model.askRemove(theme);
          }}
        >
          Remove
        </Button>
      </div>
    </li>
  );
}

function headline({ list, problem }: InstalledState): string {
  if (list === null) return problem === null ? "Reading the list..." : UNREACHABLE[problem.category].headline;
  const count = list.packages.length;
  return count === 0 ? "Nothing installed" : count === 1 ? "One theme" : `${count} themes`;
}

function lead({ list, problem, reading, dragging }: InstalledState): string {
  if (reading !== null) return `Reading ${reading}...`;
  if (dragging) return "Drop the file to see what is in it. Nothing is installed yet.";
  if (problem !== null) {
    return list === null ? UNREACHABLE[problem.category].detail : `The core did not answer just now, so this list may be old. ${problem.message}`;
  }
  return "Drop a .glint file anywhere in this window, or choose one. It works offline, and you see what a theme asks for before it is installed.";
}

export interface InstalledPageProps {
  model: InstalledModel;
}

export function InstalledPage({ model }: InstalledPageProps) {
  const state = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    void model.load();
  }, [model]);

  return (
    <div className="stage home installed">
      <header className="page-header">
        <h1>Installed</h1>
        <FileInput
          accept=".glint"
          value={NO_FILES}
          onValueChange={([file]) => {
            if (file) void model.choose(file);
          }}
          onReject={([rejected]) => {
            if (rejected) model.refuse(rejected.file.name);
          }}
        >
          <FileInputTrigger className="button">Choose a file</FileInputTrigger>
        </FileInput>
      </header>
      <section className="status">
        <h2 className="headline" ref={heading} tabIndex={-1}>
          {headline(state)}
        </h2>
        <p className="lead" aria-live="polite">
          {lead(state)}
        </p>
        <div className="notices" aria-live="polite">
          {state.notice && <NoticePlate notice={state.notice} key={state.notice.text} />}
        </div>
        {state.list !== null && state.list.packages.length > 0 && (
          <ul className="plate themes" aria-label="Installed themes">
            {state.list.packages.map((theme) => (
              <ThemeRow
                key={theme.digest}
                theme={theme}
                activeDigest={state.list?.active?.digest}
                model={model}
                onAsk={(element) => {
                  opener.current = element;
                }}
              />
            ))}
          </ul>
        )}
      </section>
      <QuestionDialog
        question={state.question}
        onConfirm={(fallback) => model.confirm(fallback)}
        onDismiss={() => model.dismiss()}
        // The row's button when it is still there, else the page's heading.
        finalFocus={() => (opener.current?.isConnected ? opener.current : heading.current)}
      />
    </div>
  );
}
