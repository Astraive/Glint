// The Installed page: every installed theme with where it came from, its
// version and who uses it; pin, export, remove and use; and the way in for a
// .glint file. The stack behind it lifts apart while a file is on its way.

import { Button } from "@ui-sdk/react/button";
import { Toggle } from "@ui-sdk/react/toggle";
import { useEffect, useId, useRef, useSyncExternalStore } from "react";
import type { InstalledTheme } from "../ipc.ts";
import { Notices, ToneText } from "../parts.tsx";
import { refusal } from "../states.ts";
import { UNREACHABLE } from "../status.ts";
import { ChooseFile } from "./ChooseFile.tsx";
import type { InstalledModel, InstalledState } from "./model.ts";
import { QuestionDialog } from "./QuestionDialog.tsx";
import { dateText, isDownload, originText, usageOf } from "./words.ts";

const USE_TONES = { active: "ok", used: "attention", unused: "down" } as const;

interface ThemeRowProps {
  theme: InstalledTheme;
  activeDigest: string | undefined;
  model: InstalledModel;
  /** The ID of the text that says why nothing can be changed, if so. */
  refused: string | undefined;
  onAsk: (opener: HTMLElement) => void;
}

function ThemeRow({ theme, activeDigest, model, refused, onAsk }: ThemeRowProps) {
  const off = refused !== undefined;
  const { use, text } = usageOf(theme, activeDigest);
  const name = `${theme.id} ${theme.version}`;
  return (
    <li className="theme" data-use={use}>
      <div className="theme-about">
        <h3>{theme.id}</h3>
        <p>
          {theme.version}, {originText(theme)}, installed {dateText(theme.installed_at)}
        </p>
        <p className="theme-use">
          <ToneText tone={USE_TONES[use]} text={text} />
        </p>
      </div>
      <div className="theme-actions">
        <Button
          className="button quiet"
          aria-label={`Use ${name}`}
          aria-describedby={refused}
          disabled={off || use === "active"}
          onClick={(event) => {
            onAsk(event.currentTarget);
            return model.askUse(theme);
          }}
        >
          Use
        </Button>
        {isDownload(theme) && (
          <Button
            className="button quiet"
            aria-label={`Update ${name}`}
            aria-describedby={refused}
            disabled={off}
            pendingAnnouncement={`Asking where ${name} came from`}
            onClick={(event) => {
              onAsk(event.currentTarget);
              return model.askUpdate(theme);
            }}
          >
            Update
          </Button>
        )}
        {theme.updated_from && (
          <Button
            className="button quiet"
            aria-label={`Go back from ${name} to ${theme.updated_from}`}
            aria-describedby={refused}
            disabled={off}
            onClick={(event) => {
              onAsk(event.currentTarget);
              return model.askGoBack(theme);
            }}
          >
            Go back
          </Button>
        )}
        <Toggle
          className="button quiet"
          aria-label={`Pin ${name}`}
          aria-describedby={refused}
          disabled={off}
          pressed={theme.pinned ?? false}
          onPressedChange={(pinned) => void model.pin(theme, pinned)}
        >
          Pin
        </Toggle>
        <Button className="button quiet" aria-label={`Export ${name}`} aria-describedby={refused} disabled={off} onClick={() => model.exportTheme(theme)}>
          Export
        </Button>
        <Button
          className="button quiet"
          aria-label={`Remove ${name}`}
          aria-describedby={refused}
          disabled={off}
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
  /** Show both versions of the open update on the Preview page. */
  onCompare?: () => void;
}

export function InstalledPage({ model, onCompare }: InstalledPageProps) {
  const state = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const refused = refusal(state.problem);
  const refusedId = useId();

  useEffect(() => {
    model.resume();
    void model.load();
  }, [model]);

  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1 tabIndex={-1}>Installed</h1>
        <ChooseFile onChoose={(file) => void model.choose(file)} onRefuse={(name) => model.refuse(name)} offBecause={refused === null ? undefined : refusedId} />
      </header>
      <section className="status">
        <h2 className="headline" ref={heading} tabIndex={-1}>
          {headline(state)}
        </h2>
        <p className="lead" aria-live="polite">
          {lead(state)}
        </p>
        {refused !== null && (
          <p className="aside" id={refusedId}>
            {refused}
          </p>
        )}
        <Notices notice={state.notice} onSave={() => model.saveReport()} />
        {state.list !== null && state.list.packages.length > 0 && (
          <ul className="plate themes" aria-label="Installed themes">
            {state.list.packages.map((theme) => (
              <ThemeRow
                key={theme.digest}
                theme={theme}
                activeDigest={state.list?.active?.digest}
                model={model}
                refused={refused === null ? undefined : refusedId}
                onAsk={(element) => {
                  opener.current = element;
                }}
              />
            ))}
          </ul>
        )}
      </section>
      <QuestionDialog
        question={state.aside ? null : state.question}
        onAllow={(permission, yes) => model.allow(permission, yes)}
        onRead={(yes) => model.read(yes)}
        onCompare={() => {
          model.compare();
          onCompare?.();
        }}
        onConfirm={(fallback) => model.confirm(fallback)}
        onDismiss={() => model.dismiss()}
        // The row's button when it is still there, else the page's heading.
        finalFocus={() => (opener.current?.isConnected ? opener.current : heading.current)}
      />
    </div>
  );
}
