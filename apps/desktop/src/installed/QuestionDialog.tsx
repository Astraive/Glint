// The questions before something changes: what a package is and asks for
// before it is installed or used (MGR-004), and what removing a theme does to
// the profiles that use it (INS-009).

import type { ReactNode } from "react";
import { AskDialog } from "../AskDialog.tsx";
import type { InstalledTheme, ThemeReview } from "../ipc.ts";
import type { Question } from "./model.ts";
import { incompatibility } from "../states.ts";
import { nameWarning, permissionViews, platformWarning, removalOf, reviewFacts, revokeText } from "./words.ts";

/** Everything the review says. Text only: nothing of the package is rendered. */
export function ReviewDetails({ review }: { review: ThemeReview }) {
  const permissions = permissionViews(review);
  const warnings = [incompatibility(review), platformWarning(review), nameWarning(review)].filter((text) => text !== null);
  return (
    <>
      {review.description && <p className="review-words">“{review.description}”</p>}
      {warnings.map((text) => (
        <p className="review-warning" key={text}>
          {text}
        </p>
      ))}
      <dl className="rows review-facts">
        {reviewFacts(review).map((row) => (
          <div key={row.label}>
            <dt>{row.label}</dt>
            <dd>{row.value}</dd>
          </div>
        ))}
      </dl>
      <h3>Permissions</h3>
      {permissions.length === 0 ? (
        <p>It asks for none.</p>
      ) : (
        <>
          <ul className="permissions">
            {permissions.map((permission) => (
              <li key={permission.id}>
                <strong>{permission.reason}</strong>
                <span>
                  {permission.about}. {permission.granted ? "Granted." : "Not granted."} {permission.host}
                </span>
                <code>{permission.id}</code>
              </li>
            ))}
          </ul>
          <h3>How to revoke</h3>
          <p>{revokeText(review)}</p>
        </>
      )}
    </>
  );
}

interface Texts {
  title: string;
  description: string;
  details?: ReactNode;
  /** The answers besides closing; the last one is the usual one. */
  answers: { text: string; fallback?: boolean }[];
}

function removalTexts(theme: InstalledTheme): Texts {
  const name = `${theme.id} ${theme.version}`;
  const removal = removalOf(theme);
  switch (removal.kind) {
    case "pinned":
      return { title: `${name} is pinned`, description: "A pinned theme is kept. Unpin it first, then remove it.", answers: [] };
    case "default":
      return {
        title: `${name} is in use`,
        description: `It is the default theme that others fall back to. Give ${theme.profiles?.join(", ")} another theme first.`,
        answers: [],
      };
    case "used":
      return {
        title: `Remove ${name}?`,
        description:
          "Profiles still use it. You can keep it, or remove it anyway. A profile that has it as its theme gets the default theme; where only a surface comes from it, the profile's own theme takes over. Their other settings stay.",
        details: (
          <ul className="profiles" aria-label="Profiles that use it">
            {removal.profiles.map((profile) => (
              <li key={profile}>{profile}</li>
            ))}
          </ul>
        ),
        answers: [{ text: "Remove anyway", fallback: true }],
      };
    case "free":
      return {
        title: `Remove ${name}?`,
        description: "No profile uses it. You can import its file again later; export it first if you no longer have the file.",
        answers: [{ text: "Remove" }],
      };
  }
}

/** The words of a question; `null` closes the dialog. */
export function questionTexts(question: Question): Texts {
  if (question.kind === "remove") return removalTexts(question.theme);
  const { review } = question;
  const details = <ReviewDetails review={review} />;
  if (question.kind === "use") {
    if (incompatibility(review) !== null) {
      return { title: `${review.name} cannot be used here`, description: "It stays installed, and the theme in use does not change.", details, answers: [] };
    }
    return {
      title: `Use ${review.name}?`,
      description: `It becomes the theme of the profile ${review.profile_id}. You can change back at any time.`,
      details,
      answers: [{ text: "Use this theme" }],
    };
  }
  return {
    title: review.installed ? `${review.name} is installed already` : `Install ${review.name}?`,
    description: review.installed
      ? "This is the same package. Installing it again only repairs damaged files."
      : "It is added to your themes. The theme in use does not change.",
    details,
    answers: [{ text: review.installed ? "Install again" : "Install" }],
  };
}

export interface QuestionDialogProps {
  question: Question | null;
  onConfirm: (fallback: boolean) => Promise<void>;
  onDismiss: () => void;
  finalFocus: () => HTMLElement | null;
}

export function QuestionDialog({ question, onConfirm, onDismiss, finalFocus }: QuestionDialogProps) {
  const texts = question === null ? null : questionTexts(question);
  return (
    <AskDialog
      ask={
        texts && {
          ...texts,
          answers: texts.answers.map(({ text, fallback }) => ({ text, act: () => onConfirm(fallback ?? false) })),
        }
      }
      onDismiss={onDismiss}
      finalFocus={finalFocus}
    />
  );
}
