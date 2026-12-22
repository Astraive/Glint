// The Customize page: profiles that mix themes per surface (PRF-004). Every
// surface says which theme it comes from, and changing one leaves the others
// alone. Colours, assets and monitor layout are not built yet.

import { Button } from "@ui-sdk/react/button";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { type Ask, AskDialog } from "../AskDialog.tsx";
import { surfaceName } from "../integrations/words.ts";
import type { Bridge, Profile, ProfileTheme } from "../ipc.ts";
import { Notices, ToneText } from "../parts.tsx";
import { UNREACHABLE } from "../status.ts";
import { CustomizeModel, type CustomizeQuestion, type CustomizeState, type Lender } from "./model.ts";

/** The core keeps this one for safe mode; nobody edits it. */
const SAFE_MODE = "safe-mode";

const DEFAULT_THEME = "The theme that comes with Glint";

function themeText(theme: ProfileTheme | null): string {
  return theme === null ? DEFAULT_THEME : `${theme.id} ${theme.version}`;
}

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
  onUse: () => Promise<void>;
  onSurface: (surface: string, opener: HTMLElement) => void;
}

function ProfilePlate({ profile, lenders, onUse, onSurface }: ProfilePlateProps) {
  const surfaces = surfacesOf(profile, lenders);
  const fixed = profile.id === SAFE_MODE;
  return (
    <li className="plate section">
      <div className="profile-head">
        <h3>{profile.name}</h3>
        <ToneText tone={profile.active ? "ok" : "down"} text={profile.active ? "In use" : "Not in use"} />
        {!fixed && (
          <Button className="button quiet" aria-label={`Use ${profile.id}`} disabled={profile.active} onClick={onUse}>
            Use
          </Button>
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

/** The themes a surface can come from; the one it comes from now is left out. */
export function surfaceAsk(
  { profile, surface }: Extract<CustomizeQuestion, { kind: "surface" }>,
  lenders: readonly Lender[],
  setSurface: (theme: string | null) => Promise<void>,
): Ask {
  const now = profile.surfaces[surface] ?? null;
  const base = profile.base_theme;
  const same = (lender: Lender, theme: ProfileTheme | null) => lender.id === theme?.id && lender.version === theme.version;
  const offered = lenders.filter((lender) => lender.surfaces.includes(surface) && !same(lender, now ?? base) && !same(lender, base));
  const choices = [
    ...(now ? [{ text: `The profile's own theme, ${themeText(base)}`, act: () => setSurface(null) }] : []),
    ...offered.map(({ digest, name, version }) => ({ text: `${name} ${version}`, act: () => setSurface(digest) })),
  ];
  return {
    title: `${surfaceName(surface)} from which theme?`,
    description:
      choices.length === 0
        ? "No other installed theme has this surface."
        : `Only this surface of ${profile.name} changes${profile.active ? ", at once" : ""}. The profile is locked to the exact version you choose.`,
    choices,
    answers: [],
  };
}

export function CustomizePage({ bridge, initial }: { bridge: Bridge; initial?: Partial<CustomizeState> }) {
  const [model] = useState(() => new CustomizeModel(bridge, initial));
  const state = useSyncExternalStore(model.subscribe, model.snapshot, model.snapshot);
  const [name, setName] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    void model.load();
  }, [model]);

  const ask = (question: CustomizeQuestion, element: HTMLElement) => {
    opener.current = element;
    model.ask(question);
  };

  const { question, lenders, profiles } = state;
  const shown: Ask | null =
    question === null
      ? null
      : question.kind === "surface"
        ? surfaceAsk(question, lenders, (theme) => model.setSurface(question.profile, question.surface, theme))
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
                .map((lender) => ({ text: `${lender.name} ${lender.version}`, act: () => model.create(name.trim(), lender.digest) })),
            ],
            answers: [],
          };

  return (
    <div className="stage home beside">
      <header className="page-header">
        <h1>Customize</h1>
        <Button
          className="button"
          disabled={profiles === null}
          onClick={(event) => {
            setName("");
            ask({ kind: "create" }, event.currentTarget);
          }}
        >
          New profile
        </Button>
      </header>
      <section className="status">
        <h2 className="headline" ref={heading} tabIndex={-1}>
          {headline(state)}
        </h2>
        <p className="lead" aria-live="polite">
          {lead(state)}
        </p>
        <Notices notice={state.notice} />
        {profiles !== null && profiles.length > 0 && (
          <ul className="profile-list" aria-label="Profiles">
            {profiles.map((profile) => (
              <ProfilePlate
                key={profile.id}
                profile={profile}
                lenders={lenders}
                onUse={() => model.use(profile)}
                onSurface={(surface, element) => ask({ kind: "surface", profile, surface }, element)}
              />
            ))}
          </ul>
        )}
        <p className="aside">Colours, pictures and monitor layout cannot be changed here yet (MGR-007, MGR-008).</p>
      </section>
      <AskDialog
        ask={shown}
        onDismiss={() => model.dismiss()}
        // Lists are read again, so the button may be a new one.
        finalFocus={() => (opener.current?.isConnected ? opener.current : heading.current)}
      />
    </div>
  );
}
