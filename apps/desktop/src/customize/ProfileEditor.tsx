// The editor of one profile (MGR-007): its theme, the theme of every surface,
// its colours and measures and where everything goes. It works on a draft. The
// core says what the draft would give, down to the layer that won, and "Apply"
// stores it and changes the desktop as one step, or not at all.

import { Button } from "@ui-sdk/react/button";
import { useEffect, useId, useRef, useSyncExternalStore } from "react";
import { type Ask, AskDialog } from "../AskDialog.tsx";
import { surfaceName } from "../integrations/words.ts";
import { problemText } from "../installed/words.ts";
import type { ProfileInspection } from "../ipc.ts";
import { Notices, ToneText } from "../parts.tsx";
import { plural, UNREACHABLE } from "../status.ts";
import { DEFAULT_THEME, lenderText, Reviews, surfaceAsk, themeText } from "./asks.tsx";
import { withBase, withSurface, withToken } from "./document.ts";
import { applyObstacle, type EditorModel, type EditorQuestion, type EditorState, isChanged } from "./editor.ts";
import { Field, Findings } from "./fields.tsx";
import { LayoutEditor } from "./LayoutEditor.tsx";
import type { Lender } from "./model.ts";
import { changesOf, fallbackText, findingsAt, groupName, layerText, placementText, shownText, stepsOf, tokenGroups } from "./words.ts";

/** The themes that can be the profile's own; a profile takes one version of each theme. */
export function baseAsk({ profile }: ProfileInspection, lenders: readonly Lender[], choose: (theme: Lender | null) => Promise<void>): Ask {
  const base = profile.base_theme;
  const others = Object.values(profile.surfaces);
  const able = lenders.filter(({ id, version }) => id !== "official.default" && !(id === base?.id && version === base.version));
  const offered = able.filter(({ id, version }) => !others.some((theme) => theme.id === id && theme.version !== version));
  return {
    title: "Which theme for the profile?",
    description: [
      "It supplies the colours and every surface that has no other theme. What you changed yourself stays.",
      ...(offered.length < able.length ? ["Other versions of the themes its surfaces use are left out: a profile takes one version of each."] : []),
    ].join(" "),
    choices: [
      ...(base === null ? [] : [{ text: DEFAULT_THEME, act: () => choose(null) }]),
      ...offered.map((lender) => ({ key: lender.digest, text: lenderText(lender), act: () => choose(lender) })),
    ],
    answers: [],
  };
}

export function editorAsk(question: EditorQuestion, state: EditorState, model: EditorModel, lenders: readonly Lender[], leave: () => void): Ask | null {
  const { shown } = state;
  if (shown === null) return null;
  const done = async (work: Promise<void>) => {
    model.dismiss();
    await work;
  };
  switch (question.kind) {
    case "base":
      return baseAsk(shown, lenders, (theme) => done(model.change((draft) => withBase(draft, theme))));
    case "surface":
      return {
        ...surfaceAsk({ kind: "surface", profile: shown.profile, surface: question.surface }, lenders, (digest) => {
          const theme = lenders.find((lender) => lender.digest === digest) ?? null;
          return done(model.change((draft) => withSurface(draft, question.surface, theme)));
        }),
        description: "Only the draft changes. The profile gets locked to the exact version you choose when you apply it.",
      };
    case "review":
      return {
        title: `Apply the changes to ${shown.profile.id}?`,
        description: `${question.reviews.length === 1 ? "A theme comes" : `${question.reviews.length} themes come`} into use that ${question.reviews.length === 1 ? "is" : "are"} not in use now. You can change back at any time.`,
        details: <Reviews reviews={question.reviews} />,
        answers: [{ text: "Apply", act: () => model.save() }],
      };
    case "leave":
      return {
        title: "Leave without applying?",
        description: "Your changes to this profile are lost then. The profile stays as it is stored.",
        answers: [{ text: "Leave", act: async () => leave() }],
      };
  }
}

function Inspector({ state, host, onAsk }: { state: EditorState & { shown: ProfileInspection }; host: string; onAsk: (question: EditorQuestion, opener: HTMLElement) => void }) {
  const { shown } = state;
  return (
    <div className="plate section">
      <h3>Surfaces</h3>
      <p>Glint asks the themes from top to bottom and takes a surface from the first one that has it.</p>
      <ul className="facts surfaces" aria-label="Surfaces and where they come from">
        {Object.entries(shown.plan.surfaces).map(([id, planned]) => {
          const name = surfaceName(id);
          const { tone, text } = shownText(id, shown, host);
          return (
            <li key={id}>
              <strong>{name}</strong>
              <Button className="button quiet" aria-label={`Change the theme of ${name}`} onClick={(event) => onAsk({ kind: "surface", surface: id }, event.currentTarget)}>
                Change
              </Button>
              <div className="origin">
                <span>
                  From {planned.theme.id} {planned.theme.version}. {layerText(planned.layer)}.
                </span>
                <ToneText tone={tone} text={text} />
                <details>
                  <summary>How {name} was chosen</summary>
                  <ol>
                    {stepsOf(id, shown).map(({ title, theme, has, wins }) => (
                      <li key={title}>
                        {title}, {theme}: {wins ? <strong>supplies it</strong> : has ? "has it too" : "does not have it"}.
                      </li>
                    ))}
                  </ol>
                  <p>{fallbackText(id, shown)}</p>
                  <p>
                    {placementText(planned.placement)}. {planned.placementLayer === undefined ? "The theme placed it." : `${layerText(planned.placementLayer)}.`}
                  </p>
                </details>
                <Findings items={findingsAt(shown.plan.diagnostics, `/surfaces/${id}`)} />
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function TokenRow({ name, state, model }: { name: string; state: EditorState & { shown: ProfileInspection }; model: EditorModel }) {
  const { shown, document } = state;
  const said = useId();
  const token = shown.plan.tokens[name];
  if (token === undefined) return null;
  const own = document?.tokenOverrides?.[name];
  const findings = findingsAt(shown.plan.diagnostics, `/tokenOverrides/${name}`);
  return (
    <li>
      <Field label={name} long={/^(font\.family|elevation|motion\.easing)/.test(name)} value={String(own ?? token.value)} describedBy={said} onCommit={(value) => void model.change((draft) => withToken(draft, name, value))} />
      <Button className="button quiet" aria-label={`${name}: take back your change`} disabled={own === undefined} onClick={() => model.change((draft) => withToken(draft, name, null))}>
        Take back
      </Button>
      <div id={said} className="origin">
        <span>
          {token.value.startsWith("#") && <span className="swatch" style={{ background: token.value }} />}
          {layerText(token.layer)}
          {token.theme ? `, ${token.theme}` : ""}
          {own !== undefined && String(own) !== token.value ? `: ${token.value}` : ""}
        </span>
        <Findings items={findings} />
      </div>
    </li>
  );
}

function Tokens({ state, model }: { state: EditorState & { shown: ProfileInspection }; model: EditorModel }) {
  const { shown, document } = state;
  const own = document?.tokenOverrides ?? {};
  // A name that Glint does not know is in the profile, but in no plan.
  const strange = Object.keys(own).filter((name) => shown.plan.tokens[name] === undefined);
  return (
    <div className="plate section">
      <h3>Colours and measures</h3>
      <p>They count for every surface of the profile. A colour that would make text hard to read is not used.</p>
      {tokenGroups(Object.keys(shown.plan.tokens)).map(([group, names]) => {
        const changed = names.filter((name) => own[name] !== undefined).length;
        return (
          <details key={group}>
            <summary>
              {groupName(group)}
              {changed > 0 ? `, ${plural(changed, "change")}` : ""}
            </summary>
            <ul className="facts surfaces" aria-label={groupName(group)}>
              {names.map((name) => (
                <TokenRow name={name} state={state} model={model} key={name} />
              ))}
            </ul>
          </details>
        );
      })}
      {strange.length > 0 && (
        <ul className="facts surfaces" aria-label="Values without a use">
          {strange.map((name) => (
            <li key={name}>
              <code>{name}</code>
              <Button className="button quiet" aria-label={`Remove ${name}`} onClick={() => model.change((draft) => withToken(draft, name, null))}>
                Remove
              </Button>
              <Findings items={findingsAt(shown.plan.diagnostics, `/tokenOverrides/${name}`)} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Changes({ state }: { state: EditorState & { shown: ProfileInspection } }) {
  const { stored, shown, checking } = state;
  const changes = stored === null ? [] : changesOf(stored, shown);
  const waiting = shown.plan.diagnostics.filter(({ severity }) => severity !== "info");
  return (
    <div className="plate section" aria-busy={checking}>
      <h3>What applying changes</h3>
      <p aria-live="polite">{checking ? "Asking the core..." : changes.length === 0 ? "Nothing yet." : `${plural(changes.length, "change")}.`}</p>
      {changes.length > 0 && (
        <ul className="facts" aria-label="Changes">
          {changes.map((change) => (
            <li key={change}>{change}</li>
          ))}
        </ul>
      )}
      {waiting.length > 0 && (
        <>
          <p>What does not work as the profile asks for it:</p>
          <Findings items={waiting} />
        </>
      )}
    </div>
  );
}

export interface ProfileEditorProps {
  /** Holds the draft, and outlives this page. */
  model: EditorModel;
  lenders: readonly Lender[];
  onLeave: () => void;
}

export function ProfileEditor({ model, lenders, onLeave }: ProfileEditorProps) {
  const state = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const { stored, shown, problem, past, question, notice, system } = state;
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const why = useId();

  useEffect(() => {
    // The button that led here is gone. Somebody who comes back with the draft
    // came by the sidebar, and stays there.
    if (model.snapshot().stored === null) heading.current?.focus();
    if (!isChanged(model.snapshot())) void model.open();
    // A question is not asked again on the way back.
    return () => model.dismiss();
  }, [model]);

  const ask = (next: EditorQuestion, element: HTMLElement) => {
    opener.current = element;
    model.ask(next);
  };
  const changed = isChanged(state);
  const obstacle = applyObstacle(state);
  const known = shown === null ? null : { ...state, shown };
  const host = system?.report.system.os ?? "";

  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1>Customize</h1>
        <div className="section-actions">
          <Button className="button" disabled={past.length === 0} onClick={() => model.undo()}>
            Undo
          </Button>
          <Button className="button" onClick={(event) => (changed ? ask({ kind: "leave" }, event.currentTarget) : onLeave())}>
            All profiles
          </Button>
          <Button
            className="button metal"
            disabled={obstacle !== null}
            aria-describedby={why}
            pendingAnnouncement="Applying the changes"
            onClick={(event) => {
              opener.current = event.currentTarget;
              return model.apply();
            }}
          >
            Apply
          </Button>
        </div>
      </header>
      <section className="status">
        <h2 className="headline" ref={heading} tabIndex={-1}>
          {stored?.profile.name ?? model.profile}
        </h2>
        <p className="lead" id={why}>
          {stored === null
            ? problem === null
              ? "Reading the profile..."
              : (UNREACHABLE[problem.category]?.detail ?? "The profile could not be read.")
            : (obstacle ?? (stored.profile.active ? "Your desktop changes when you apply, all of it or nothing." : "This profile is not in use, so applying only stores it."))}
        </p>
        <Notices notice={notice} />
        {problem !== null && (
          <p className="plate section" role="alert">
            {problemText(problem)} <code>{problem.code}</code>
          </p>
        )}
        {known && (
          <>
            <Changes state={known} />
            <div className="plate section">
              <div className="profile-head">
                <h3>Theme</h3>
                <Button className="button quiet" aria-label="Change the theme of the profile" onClick={(event) => ask({ kind: "base" }, event.currentTarget)}>
                  Change
                </Button>
              </div>
              <p>{themeText(known.shown.profile.base_theme)}</p>
              {known.shown.profile.locked.length > 0 && (
                <ul className="facts" aria-label="Exact versions">
                  {known.shown.profile.locked.map(({ id, version, digest }) => (
                    <li key={digest}>
                      <strong>
                        {id} {version}
                      </strong>
                      <code>{digest}</code>
                    </li>
                  ))}
                </ul>
              )}
              <Findings items={findingsAt(known.shown.plan.diagnostics, "/baseTheme")} />
              {changed && (
                <div className="section-actions">
                  <Button className="button quiet" onClick={() => model.reset()}>
                    Take back every change
                  </Button>
                </div>
              )}
            </div>
            <LayoutEditor state={state} model={model} />
            <Inspector state={known} host={host} onAsk={ask} />
            <Tokens state={known} model={model} />
          </>
        )}
      </section>
      <AskDialog
        ask={question === null ? null : editorAsk(question, state, model, lenders, onLeave)}
        onDismiss={() => model.dismiss()}
        finalFocus={() => (opener.current?.isConnected && !opener.current.matches(":disabled") ? opener.current : heading.current)}
      />
    </div>
  );
}
