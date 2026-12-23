// The Customize page: profiles that mix themes per surface (PRF-004). Every
// surface says which theme it comes from, and changing one leaves the others
// alone. The editor behind "Edit" changes everything else (MGR-007, MGR-008).

import { Button } from "@ui-sdk/react/button";
import { useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import { type Ask, AskDialog } from "../AskDialog.tsx";
import { surfaceName } from "../integrations/words.ts";
import type { Bridge, Profile } from "../ipc.ts";
import { Notices, ToneText } from "../parts.tsx";
import { refusal, SAFE_MODE } from "../states.ts";
import { UNREACHABLE } from "../status.ts";
import { DEFAULT_THEME, lenderText, reviewAsk, surfaceAsk, themeText } from "./asks.tsx";
import { CustomizeModel, type CustomizeQuestion, type CustomizeState, type Lender } from "./model.ts";
import { ProfileEditor } from "./ProfileEditor.tsx";

/** Every surface the profile has or another installed theme could give it. */
export function surfacesOf(profile: Profile, lenders: readonly Lender[]): { id: string; from: string; own: boolean }[] {
  const base = lenders.find(({ id, version }) => id === profile.base_theme?.id && version === profile.base_theme.version);
  const ids = new Set([...(base?.surfaces ?? []), ...Object.keys(profile.surfaces), ...lenders.flatMap(({ surfaces }) => surfaces)]);
  return [...ids].sort().map((id) => {
    const other = profile.surfaces[id];
    if (other) return { id, from: themeText(other), own: false };
    if (base && !base.surfaces.includes(id)) return { id, from: DEFAULT_THEME, own: true };
    return { id, from: themeText(profile.base_theme), own: true };
  });
}

function headline({ profiles, problem }: CustomizeState): string {
  if (profiles === null) return problem === null ? "Reading the profiles..." : UNREACHABLE[problem.category].headline;
  if (profiles.length === 0) return "No profile yet";
  const active = profiles.find((profile) => profile.active);
  return active ? active.name : "No profile in use";
}

function lead({ profiles, problem }: CustomizeState): string {
  if (problem !== null) return profiles === null ? UNREACHABLE[problem.category].detail : `The core did not answer just now, so this may be old. ${problem.message}`;
  if (profiles?.length === 0) return "A profile mixes your themes. Use a theme on the Installed page, or make a profile here.";
  return "A profile mixes your themes: one for everything, others for single surfaces. Changing one surface leaves the rest alone, and a theme update never changes a profile.";
}

interface ProfilePlateProps {
  profile: Profile;
  lenders: readonly Lender[];
  /** The ID of the text that says why nothing can be changed, if so. */
  refused: string | undefined;
  onEdit: () => void;
  onUse: (opener: HTMLElement) => Promise<void>;
  onSurface: (surface: string, opener: HTMLElement) => void;
}

function ProfilePlate({ profile, lenders, refused, onEdit, onUse, onSurface }: ProfilePlateProps) {
  const off = refused !== undefined;
  const surfaces = surfacesOf(profile, lenders);
  const fixed = profile.id === SAFE_MODE;
  return (
    <li className="plate section">
      <div className="profile-head">
        <h3>{profile.name}</h3>
        <ToneText tone={profile.active ? "ok" : "down"} text={profile.active ? "In use" : "Not in use"} />
        {!fixed && (
          <div className="section-actions">
            <Button className="button quiet" aria-label={`Edit ${profile.id}`} aria-describedby={refused} disabled={off} onClick={onEdit}>
              Edit
            </Button>
            <Button className="button quiet" aria-label={`Use ${profile.id}`} aria-describedby={refused} disabled={off || profile.active} onClick={(event) => onUse(event.currentTarget)}>
              Use
            </Button>
          </div>
        )}
      </div>
      <p>
        {fixed ? "Safe mode. " : ""}Everything from {themeText(profile.base_theme)}, unless a surface says otherwise.
      </p>
      {!fixed && surfaces.length > 0 && (
        <ul className="facts surfaces" aria-label={`Surfaces of ${profile.id}`}>
          {surfaces.map(({ id, from, own }) => (
            <li key={id}>
              <strong>{surfaceName(id)}</strong>
              <span>{own ? from : `${from}, chosen for this surface`}</span>
              <Button
                className="button quiet"
                aria-label={`Change ${surfaceName(id)} of ${profile.id}`}
                aria-describedby={refused}
                disabled={off}
                onClick={(event) => onSurface(id, event.currentTarget)}
              >
                Change
              </Button>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

export function CustomizePage({ bridge, initial }: { bridge: Bridge; initial?: Partial<CustomizeState> }) {
  const [model] = useState(() => new CustomizeModel(bridge, initial));
  const state = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const [name, setName] = useState("");
  /** The profile that the editor shows in place of the list. */
  const [editing, setEditing] = useState<string | null>(null);
  const [edited, setEdited] = useState<string | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    void model.load();
  }, [model]);

  const ask = (question: CustomizeQuestion, element: HTMLElement) => {
    opener.current = element;
    model.ask(question);
  };

  const { question, lenders, profiles, notice } = state;

  // The button that was pressed is off once its profile is in use.
  useEffect(() => {
    if (notice !== null && question === null && opener.current?.matches(":disabled")) heading.current?.focus();
  }, [notice, question]);

  // Back from the editor: where it was opened from.
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (editing === null && edited !== null) list.current?.querySelector<HTMLElement>(`[aria-label="Edit ${edited}"]`)?.focus();
  }, [editing, edited]);

  const refused = refusal(state.problem);
  const refusedId = useId();

  const shown: Ask | null =
    question === null
      ? null
      : question.kind === "surface"
        ? surfaceAsk(question, lenders, (theme) => model.setSurface(question.profile, question.surface, theme))
        : question.kind === "review"
          ? reviewAsk(question, () => model.confirm())
          : {
              title: "New profile",
              description: "Give it a short name in small letters, digits and hyphens, then choose the theme it starts from. It is not in use until you choose it.",
              details: (
                <label className="field">
                  Name
                  <input
                    value={name}
                    onChange={(event) => setName(event.currentTarget.value)}
                    placeholder="work"
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={128}
                  />
                </label>
              ),
              choices: [
                { text: DEFAULT_THEME, act: () => model.create(name.trim(), "default") },
                ...lenders
                  .filter(({ id }) => id !== "official.default")
                  .map((lender) => ({ key: lender.digest, text: lenderText(lender), act: () => model.create(name.trim(), lender.digest) })),
              ],
              answers: [],
            };

  if (editing !== null) {
    return (
      <ProfileEditor
        bridge={bridge}
        profile={editing}
        lenders={lenders}
        onLeave={() => {
          setEditing(null);
          void model.load();
        }}
      />
    );
  }
  return (
    <div className="stage home beside" ref={list}>
      <header className="page-header">
        <h1>Customize</h1>
        <div className="section-actions">
          <Button className="button" onClick={() => model.load()} pendingAnnouncement="Reading the profiles">
            Check again
          </Button>
          <Button
            className="button"
            aria-describedby={refused === null ? undefined : refusedId}
            disabled={profiles === null || refused !== null}
            onClick={(event) => {
              setName("");
              ask({ kind: "create" }, event.currentTarget);
            }}
          >
            New profile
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
        {refused !== null && (
          <p className="aside" id={refusedId}>
            {refused}
          </p>
        )}
        <Notices notice={notice} />
        {profiles !== null && profiles.length > 0 && (
          <ul className="profile-list" aria-label="Profiles">
            {profiles.map((profile) => (
              <ProfilePlate
                key={profile.id}
                profile={profile}
                lenders={lenders}
                refused={refused === null ? undefined : refusedId}
                onEdit={() => {
                  setEdited(profile.id);
                  setEditing(profile.id);
                }}
                onUse={(element) => {
                  opener.current = element;
                  return model.use(profile);
                }}
                onSurface={(surface, element) => ask({ kind: "surface", profile, surface }, element)}
              />
            ))}
          </ul>
        )}
      </section>
      <AskDialog
        ask={shown}
        onDismiss={() => model.dismiss()}
        // Lists are read again, so the button may be a new one, or off.
        finalFocus={() => (opener.current?.isConnected && !opener.current.matches(":disabled") ? opener.current : heading.current)}
      />
    </div>
  );
}
