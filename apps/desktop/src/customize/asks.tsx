// The questions of the Customize page and its editor: which theme a surface
// comes from, and the review of what comes into use.

import type { Ask } from "../AskDialog.tsx";
import { claimed } from "../claimed.ts";
import { surfaceName } from "../integrations/words.ts";
import { ReviewDetails } from "../installed/QuestionDialog.tsx";
import type { ProfileTheme, ThemeReview } from "../ipc.ts";
import type { CustomizeQuestion, Lender } from "./model.ts";

export const DEFAULT_THEME = "The theme that comes with Glint";

export function themeText(theme: ProfileTheme | null): string {
  return theme === null ? DEFAULT_THEME : `${theme.id} ${theme.version}`;
}

/** Two themes can have the same name, so the ID is always there. */
export function lenderText({ name, version, id }: Lender): string {
  return `${claimed(name)} ${version} (${id})`;
}

/**
 * The themes a surface can come from; the one it comes from now is left out,
 * and so is what the core refuses: a profile takes one version of a theme.
 */
export function surfaceAsk(
  { profile, surface }: Extract<CustomizeQuestion, { kind: "surface" }>,
  lenders: readonly Lender[],
  setSurface: (theme: string | null) => Promise<void>,
): Ask {
  const now = profile.surfaces[surface] ?? null;
  const base = profile.base_theme;
  const same = (lender: Lender, theme: ProfileTheme | null) => lender.id === theme?.id && lender.version === theme.version;
  const { [surface]: _, ...others } = profile.surfaces;
  const fixed = [base, ...Object.values(others)];
  const able = lenders.filter((lender) => lender.surfaces.includes(surface) && !same(lender, now ?? base) && !same(lender, base));
  const offered = able.filter(({ id, version }) => !fixed.some((theme) => theme?.id === id && theme.version !== version));
  const choices = [
    ...(now ? [{ text: `The profile's own theme, ${themeText(base)}`, act: () => setSurface(null) }] : []),
    ...offered.map((lender) => ({ key: lender.digest, text: lenderText(lender), act: () => setSurface(lender.digest) })),
  ];
  return {
    title: `${surfaceName(surface)} from which theme?`,
    description: [
      choices.length === 0
        ? "No other installed theme can give this surface."
        : `Only this surface of ${profile.name} changes. The profile is locked to the exact version you choose.`,
      ...(offered.length < able.length ? ["Other versions of the themes it already uses are left out: a profile takes one version of each."] : []),
    ].join(" "),
    choices,
    answers: [],
  };
}

/** The Installed page's review of several themes. */
export function Reviews({ reviews }: { reviews: readonly ThemeReview[] }) {
  return reviews.map((review) => {
    const title = `${claimed(review.name)} ${review.version}`;
    return (
      <section key={review.digest} aria-label={title}>
        <h3>{title}</h3>
        <ReviewDetails review={review} />
      </section>
    );
  });
}

/** The Installed page's review of every theme that comes into use. */
export function reviewAsk({ plan, reviews, again }: Extract<CustomizeQuestion, { kind: "review" }>, confirm: () => Promise<void>): Ask {
  const { profile, change } = plan;
  const what = change ? `Change ${surfaceName(change.surface)} of ${profile}?` : `Use ${profile}?`;
  const which = reviews.length === 1 ? "A theme comes into use that is not in use now." : `${reviews.length} themes come into use that are not in use now.`;
  return {
    title: again ? `The themes changed. ${what}` : what,
    description: `${which} You can change back at any time.`,
    details: <Reviews reviews={reviews} />,
    answers: [{ text: change ? "Change it" : "Use this profile", act: confirm }],
  };
}
