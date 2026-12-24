// The Preview page (MGR-003): installed themes on a simulated desktop. The
// desktop is not a part of this page. It is a window of its own over the plate
// kept free for it, so theme content never comes near the manager's commands.
// The ways back for the real desktop are always the first controls here.

import { Button } from "@ui-sdk/react/button";
import { type RefObject, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { type Ask, AskDialog } from "../AskDialog.tsx";
import { surfaceName } from "../integrations/words.ts";
import type { Bridge, InstalledTheme, Offer, Place, PreviewState } from "../ipc.ts";
import { Notices, ToneText } from "../parts.tsx";
import { QUESTIONS } from "../settings/SettingsPage.tsx";
import { UNREACHABLE } from "../status.ts";
import { PreviewModel, type PreviewPageState, type PreviewQuestion } from "./model.ts";

/** How often the page asks what the preview shows. */
const REFRESH_MS = 1000;
/** How often it looks where the plate is, besides when it scrolls. */
const PLACE_MS = 250;

/** Before the first preview says it itself. */
const WHAT = "Your installed themes on a made-up desktop, with made-up data. Nothing on this computer changes.";

function themeText(themes: readonly InstalledTheme[] | null, digest: string | null): string {
  const theme = themes?.find((entry) => entry.digest === digest);
  return theme ? `${theme.id} ${theme.version}` : "None";
}

function headline({ shown, problem, themes, theme }: PreviewPageState): string {
  if (problem !== null) return themes === null ? UNREACHABLE[problem.category].headline : "No preview";
  if (themes !== null && theme === null) return "Nothing to preview";
  if (shown === null) return "Opening the preview...";
  return shown.desktops.map(({ title }) => title).join(" and ");
}

function lead({ shown, problem, themes, theme }: PreviewPageState): string {
  if (problem !== null) return themes === null ? UNREACHABLE[problem.category].detail : `${problem.message} (${problem.code})`;
  if (themes !== null && theme === null) return "No theme is installed yet. The Installed page takes a file.";
  return shown?.disclaimer ?? WHAT;
}

export function previewAsk(question: PreviewQuestion, state: PreviewPageState, model: PreviewModel): Ask {
  const { themes, theme, other, platform, shown } = state;
  if (question === "revert") {
    return {
      title: "Go back to the theme before?",
      description: "Your desktop shows the theme that was in use before this one. Asking again brings this one back.",
      answers: [{ text: "Go back", act: () => model.recover(question) }],
    };
  }
  if (question === "safe-mode") {
    const { answer, ...asked } = QUESTIONS["safe-mode"];
    return { ...asked, answers: [{ text: answer, act: () => model.recover(question) }] };
  }
  if (question === "platform") {
    return {
      title: "Which platform?",
      description: "The preview offers what Glint plans to offer there. Whether a theme works there only that system can tell.",
      choices: (shown?.platforms ?? [])
        .filter(({ id }) => id !== platform)
        .map(({ id, name }) => ({ key: id, text: name, act: () => model.choose({ platform: id }) })),
      answers: [],
    };
  }
  const compare = question === "compare";
  const choices = (themes ?? [])
    .filter(({ digest }) => digest !== (compare ? other : theme) && !(compare && digest === theme))
    .map(({ digest, id, version }) => ({
      key: digest,
      text: `${id} ${version}`,
      // What stands beside itself is no comparison.
      act: () => model.choose(compare ? { other: digest } : digest === other ? { theme: digest, other: null } : { theme: digest }),
    }));
  return {
    title: compare ? "Compare with which theme?" : "Preview which theme?",
    description: compare ? "Both are shown one above the other, for example two versions of the same theme." : "Only the preview changes. Your desktop keeps its theme.",
    choices: [...(compare && other !== null ? [{ key: "none", text: "No other theme", act: () => model.choose({ other: null }) }] : []), ...choices],
    answers: [],
  };
}

/** Tells the preview's window where it belongs, and to go away when that place is not fully there. */
function usePlace(bridge: Bridge, plate: RefObject<HTMLElement | null>, wanted: boolean) {
  useEffect(() => {
    let sent = "";
    const send = (place: Place | null) => {
      const now = JSON.stringify(place);
      if (now === sent) return;
      sent = now;
      void bridge.placePreview(place);
    };
    const look = () => {
      const page = plate.current?.closest(".page")?.getBoundingClientRect();
      const box = plate.current?.getBoundingClientRect();
      const inside = page && box && box.width > 0 && box.top >= page.top && box.bottom <= page.bottom;
      if (!wanted || !inside) return send(null);
      const scale = devicePixelRatio;
      send({ x: box.x * scale, y: box.y * scale, width: box.width * scale, height: box.height * scale });
    };
    look();
    const timer = setInterval(look, PLACE_MS);
    addEventListener("scroll", look, true);
    addEventListener("resize", look);
    return () => {
      clearInterval(timer);
      removeEventListener("scroll", look, true);
      removeEventListener("resize", look);
      send(null);
    };
  }, [bridge, plate, wanted]);
}

function Surfaces({ shown, onToggle }: { shown: PreviewState; onToggle: (surface: string) => Promise<void> }) {
  const open = new Map<string, boolean>();
  for (const { surface, shown: visible } of shown.desktops.flatMap(({ frames }) => frames)) {
    open.set(surface, visible || (open.get(surface) ?? false));
  }
  const missing = shown.desktops.flatMap(({ title, disabled }) => disabled.map((entry) => ({ ...entry, title })));
  return (
    <div className="plate section">
      <h3>Surfaces</h3>
      <ul className="facts surfaces" aria-label="Surfaces in the preview">
        {[...open].map(([surface, visible]) => (
          <li key={surface}>
            <strong>{surfaceName(surface)}</strong>
            <ToneText tone={visible ? "ok" : "down"} text={visible ? "Shown" : "Hidden"} />
            <Button className="button quiet" aria-label={`${visible ? "Hide" : "Show"} ${surfaceName(surface)}`} onClick={() => onToggle(surface)}>
              {visible ? "Hide" : "Show"}
            </Button>
          </li>
        ))}
        {missing.map(({ surface, reason, title }) => (
          <li key={`${title} ${surface}`}>
            <strong>{surfaceName(surface)}</strong>
            <span>
              Not there on this platform{shown.desktops.length > 1 ? `, for ${title}` : ""}: it {reason}.
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Findings({ shown }: { shown: PreviewState }) {
  const texts = [
    ...shown.desktops.flatMap(({ title, warnings, safeMode }) => [
      ...(safeMode ? [`${title} stopped working too often. The preview shows the default theme in its place.`] : []),
      ...warnings.map((text) => (shown.desktops.length > 1 ? `${title}: ${text}` : text)),
    ]),
    ...shown.notes,
    ...shown.refused.map(({ what, reason, count }) => `Refused ${what}: ${reason}${count > 1 ? `, ${count} times` : ""}`),
  ];
  return (
    <div className="plate section">
      <h3>What the preview noticed</h3>
      {texts.length === 0 ? (
        <p>Nothing. The platform has everything the theme names, and nothing was refused.</p>
      ) : (
        <ul>
          {[...new Set(texts)].map((text) => (
            <li key={text}>{text}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

export interface PreviewViewProps {
  state: PreviewPageState;
  model: PreviewModel;
  plate?: RefObject<HTMLDivElement | null>;
  heading?: RefObject<HTMLHeadingElement | null>;
  onAsk: (question: PreviewQuestion, opener: HTMLElement) => void;
  onEnter: () => Promise<unknown>;
  /** Back to the question about the update that is shown. */
  onReturn?: (() => void) | undefined;
}

export function PreviewView({ state, model, plate, heading, onAsk, onEnter, onReturn }: PreviewViewProps) {
  const { themes, theme, other, offer, platform, shown, notice } = state;
  const compared = other !== null || offer !== null;
  const change = (question: PreviewQuestion, label: string, name: string, value: string, able: boolean) => (
    <li>
      <strong>{label}</strong>
      <span>{value}</span>
      <Button className="button quiet" aria-label={name} disabled={!able} onClick={(event) => onAsk(question, event.currentTarget)}>
        Change
      </Button>
    </li>
  );
  return (
    <>
      <header className="page-header">
        <h1 tabIndex={-1}>Preview</h1>
        <div className="section-actions">
          {onReturn && (
            <Button className="button metal" onClick={onReturn}>
              Back to the update
            </Button>
          )}
          <Button className="button" onClick={(event) => onAsk("revert", event.currentTarget)}>
            Theme before
          </Button>
          <Button className="button" onClick={(event) => onAsk("safe-mode", event.currentTarget)}>
            Safe mode
          </Button>
        </div>
      </header>
      <section className="status">
        <h2 className="headline" ref={heading} tabIndex={-1}>
          {headline(state)}
        </h2>
        <p className="lead" aria-live="polite">
          {lead(state)}
        </p>
        <Notices notice={notice} />
        {theme !== null && (
          <>
            <div className="plate screen" data-themes={compared ? 2 : 1}>
              <div ref={plate}>
                <p>{shown === null ? "Opening..." : "The preview is here when this place is fully in view."}</p>
              </div>
            </div>
            <div className="plate section">
              <ul className="facts surfaces" aria-label="What the preview shows">
                {change("theme", "Theme", "Change the theme", themeText(themes, theme), (themes?.length ?? 0) > 1)}
                {change("compare", "Compared with", "Change what it is compared with", offer === null ? themeText(themes, other) : `${offer.name}, which is not installed`, (themes?.length ?? 0) > 1)}
                {change("platform", "Platform", "Change the platform", shown?.platforms.find(({ id }) => id === platform)?.name ?? platform, shown !== null)}
              </ul>
              <p>With the keyboard: go in, and F6 comes back out.</p>
              <div className="section-actions">
                <Button className="button" disabled={shown === null} onClick={() => onEnter()}>
                  Go into the preview
                </Button>
              </div>
            </div>
          </>
        )}
        {shown && <Surfaces shown={shown} onToggle={(surface) => model.toggle(surface)} />}
        {shown && <Findings shown={shown} />}
      </section>
    </>
  );
}

/** An installed theme and an update of it, shown before the user decides. */
export interface Comparison {
  digest: string;
  offer: Offer;
}

export interface PreviewPageProps {
  bridge: Bridge;
  comparison?: Comparison | null;
  onReturn?: () => void;
}

export function PreviewPage({ bridge, comparison = null, onReturn }: PreviewPageProps) {
  const [model] = useState(() => new PreviewModel(bridge, comparison === null ? {} : { theme: comparison.digest, offer: comparison.offer }));
  const state = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const plate = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const { question, shown } = state;

  useEffect(() => {
    void model.start();
    const timer = setInterval(() => void model.refresh(), REFRESH_MS);
    return () => {
      clearInterval(timer);
      void model.close();
    };
  }, [model]);

  // A question is on top of everything, also of the preview.
  usePlace(bridge, plate, shown !== null && question === null);

  return (
    <div className="stage home beside">
      <PreviewView
        state={state}
        model={model}
        plate={plate}
        heading={heading}
        onReturn={comparison === null ? undefined : onReturn}
        onAsk={(next, element) => {
          opener.current = element;
          model.ask(next);
        }}
        onEnter={async () => {
          plate.current?.scrollIntoView({ block: "nearest" });
          await bridge.focusPreview();
        }}
      />
      <AskDialog
        ask={question === null ? null : previewAsk(question, state, model)}
        onDismiss={() => model.dismiss()}
        finalFocus={() => (opener.current?.isConnected && !opener.current.matches(":disabled") ? opener.current : heading.current)}
      />
    </div>
  );
}
