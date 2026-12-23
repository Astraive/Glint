// The Discover page (MGR-005): what the registries list, with the systems each
// theme is for, whose ID it has and which registry lists it; what is still
// there without a network; and the way in for a file the user has already.

import { Button } from "@ui-sdk/react/button";
import { Toggle } from "@ui-sdk/react/toggle";
import { useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import { AskDialog } from "../AskDialog.tsx";
import { claimed } from "../claimed.ts";
import { ChooseFile, type ChooseFileProps } from "../installed/ChooseFile.tsx";
import { addressText, problemText } from "../installed/words.ts";
import type { Bridge, Problem } from "../ipc.ts";
import { Notices, ToneText } from "../parts.tsx";
import { refusal } from "../states.ts";
import { plural } from "../status.ts";
import type { DiscoverModel } from "./model.ts";
import { sourceAsk } from "./source.tsx";
import {
  authorText,
  borrowedName,
  type GalleryEntry,
  gallery,
  headlineOf,
  isInstalled,
  leadOf,
  obstacle,
  platformBadges,
  sourceBadge,
  sourceState,
  sourceText,
} from "./words.ts";

/** A preview image, fetched when the user asks for it and let go of with the row. */
type Picture = { url: string } | { problem: Problem };

/** For a picture that even its new drawing does not show. */
const NOT_SHOWN: Problem = { code: "GLINT_DESKTOP_PICTURE_REFUSED", category: "failure", message: "The picture cannot be shown." };

interface CardProps {
  entry: GalleryEntry;
  host: string;
  installed: boolean;
  bridge: Bridge;
  /** The ID of the text that says why nothing can be installed, if so. */
  refused?: string | undefined;
  onGet: (entry: GalleryEntry) => Promise<void>;
}

export function ThemeCard({ entry, host, installed, bridge, refused, onGet }: CardProps) {
  const { registry, theme } = entry;
  const title = claimed(theme.name);
  const name = `${title} ${theme.version}`;
  const borrowed = borrowedName(registry, theme);
  const reason = obstacle(theme, host);
  const reasonId = useId();
  const [picture, setPicture] = useState<Picture | null>(null);
  const [wanted, setWanted] = useState(false);

  useEffect(() => {
    if (!wanted) return;
    let live = true;
    let url: string | null = null;
    void bridge.discoverPreview(registry.name, theme.id, theme.version).then((answer) => {
      if (!live) return;
      if (answer.ok) url = URL.createObjectURL(new Blob([answer.value], { type: "image/png" }));
      setPicture(url !== null ? { url } : answer.ok ? null : { problem: answer.problem });
    });
    return () => {
      live = false;
      if (url !== null) URL.revokeObjectURL(url);
      setPicture(null);
    };
  }, [wanted, bridge, registry.name, theme.id, theme.version]);

  return (
    <li className="theme">
      <div className="theme-about">
        <h3>{title}</h3>
        <p>
          {theme.version}. {authorText(theme)}
        </p>
        <p>{sourceText(registry)}</p>
        <ul className="badges" aria-label={`Where ${title} is from and what it is for`}>
          {[sourceBadge(registry), ...platformBadges(theme, host)].map(({ text, tone }) => (
            <li key={text} data-tone={tone}>
              <ToneText tone={tone} text={text} />
            </li>
          ))}
        </ul>
        {borrowed !== null && <p className="theme-use">{borrowed}</p>}
        {reason !== null && (
          <p className="theme-use" id={reasonId}>
            {reason}
          </p>
        )}
        {installed && <p className="theme-use">Installed already.</p>}
      </div>
      <div className="preview" aria-live="polite">
        {wanted && picture === null && <p>Fetching the picture...</p>}
        {picture !== null && "url" in picture && (
          <img
            src={picture.url}
            alt={`Preview of ${title}, as its registry shows it`}
            onError={() => setPicture({ problem: NOT_SHOWN })}
          />
        )}
        {picture !== null && "problem" in picture && (
          <p>
            No picture. {problemText(picture.problem)} <code>{picture.problem.code}</code>
          </p>
        )}
      </div>
      <div className="theme-actions">
        <Button
          className="button quiet"
          aria-label={`Get ${name}`}
          aria-describedby={reason === null ? refused : reasonId}
          disabled={reason !== null || refused !== undefined}
          pendingAnnouncement={`Downloading ${name}`}
          onClick={() => onGet(entry)}
        >
          Get
        </Button>
        <Toggle className="button quiet" aria-label={`Picture of ${name}`} pressed={wanted} onPressedChange={setWanted}>
          Picture
        </Toggle>
      </div>
    </li>
  );
}

export interface DiscoverPageProps extends ChooseFileProps {
  model: DiscoverModel;
  bridge: Bridge;
}

export function DiscoverPage({ model, bridge, onChoose, onRefuse }: DiscoverPageProps) {
  const { discovered, problem, core, looking, installed, query, source, notice } = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);

  useEffect(() => {
    void model.load();
  }, [model]);

  const registries = discovered?.registries ?? [];
  const entries = gallery(registries, query);
  const listed = registries.some(({ themes }) => themes.length > 0);
  const now = Date.now() / 1000;
  const refused = refusal(core);
  const refusedId = useId();
  const offBecause = refused === null ? undefined : refusedId;
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1 ref={heading} tabIndex={-1}>
          Discover
        </h1>
        <div className="section-actions">
          <Button className="button" onClick={() => model.refresh()} pendingAnnouncement="Asking the registries">
            Check again
          </Button>
          <Button
            className="button"
            aria-describedby={offBecause}
            disabled={offBecause !== undefined}
            onClick={(event) => {
              opener.current = event.currentTarget;
              model.askSource();
            }}
          >
            Use an address
          </Button>
          <ChooseFile onChoose={onChoose} onRefuse={onRefuse} offBecause={offBecause} />
        </div>
      </header>
      <section className="status">
        <h2 className="headline">{headlineOf(discovered, problem !== null, looking)}</h2>
        <p className="lead" aria-live="polite">
          {leadOf(discovered, problem !== null)}
        </p>
        {refused !== null && (
          <p className="aside" id={refusedId}>
            {refused}
          </p>
        )}
        <Notices notice={notice} />
        {problem !== null && (
          <p className="plate section">
            {problemText(problem)} <code>{problem.code}</code>
          </p>
        )}
        {listed && (
          <div className="plate section gallery">
            <label className="field">
              Search the lists
              <input type="search" value={query} onChange={(event) => model.search(event.currentTarget.value)} autoComplete="off" spellCheck={false} maxLength={128} />
            </label>
            <p aria-live="polite">{query.trim() === "" ? "" : entries.length === 0 ? "No theme matches." : `${plural(entries.length, "theme")} found.`}</p>
            {entries.length > 0 && (
              <ul className="themes" aria-label="Listed themes">
                {entries.map((entry) => (
                  <ThemeCard
                    key={entry.key}
                    entry={entry}
                    host={discovered?.host ?? ""}
                    installed={isInstalled(entry.theme, installed)}
                    bridge={bridge}
                    refused={offBecause}
                    onGet={(picked) => model.get(picked)}
                  />
                ))}
              </ul>
            )}
          </div>
        )}
        {registries.length > 0 && (
          <div className="plate section">
            <h3>Where they come from</h3>
            <ul className="facts" aria-label="Registries">
              {registries.map((registry) => {
                const { tone, text } = sourceState(registry, now);
                return (
                  <li key={registry.name}>
                    <strong>{registry.name}</strong>
                    <ToneText tone={tone} text={text} />
                    <span>
                      {sourceBadge(registry).text}
                      {registry.title !== null && registry.title !== registry.name ? `. It calls itself “${claimed(registry.title)}”.` : "."}
                    </span>
                    <code>{addressText(registry.url)}</code>
                    {registry.problem !== null && (
                      <span>
                        {problemText(registry.problem)} <code>{registry.problem.code}</code>
                      </span>
                    )}
                  </li>
                );
              })}
            </ul>
            <p>Nobody but its owner checks what a registry lists. “Use an address” adds one.</p>
          </div>
        )}
      </section>
      <AskDialog
        ask={
          source &&
          sourceAsk(source, {
            onType: (change) => model.typeSource(change),
            onLook: () => model.lookAtSource(),
            onTake: () => model.takeSource(),
          })
        }
        onDismiss={() => model.dismissSource()}
        finalFocus={() => (opener.current?.isConnected ? opener.current : heading.current)}
      />
    </div>
  );
}
