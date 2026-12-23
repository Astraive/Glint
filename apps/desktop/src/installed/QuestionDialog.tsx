// The questions before something changes: what a package is and asks for
// before it is installed or used (MGR-004), and what removing a theme does to
// the profiles that use it (INS-009).

import {
  Dialog,
  DialogBackdrop,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@ui-sdk/react/dialog";
import { type ReactNode, useRef } from "react";
import type { InstalledTheme, ThemeReview } from "../ipc.ts";
import type { Question } from "./model.ts";
import { nameWarning, permissionViews, platformWarning, removalOf, reviewFacts, revokeText } from "./words.ts";

/** Everything the review says. Text only: nothing of the package is rendered. */
export function ReviewDetails({ review }: { review: ThemeReview }) {
  const permissions = permissionViews(review);
  const warnings = [platformWarning(review), nameWarning(review)].filter((text) => text !== null);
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
  // The last question stays readable while the dialog closes.
  const last = useRef<Question | null>(null);
  if (question !== null) last.current = question;
  const shown = question ?? last.current;
  const texts = shown === null ? null : questionTexts(shown);
  return (
    <Dialog
      open={question !== null}
      onOpenChange={(open, details) => {
        // An answer closes the question itself, once it is carried out.
        if (!open && details.reason !== "action") onDismiss();
      }}
      pendingAnnouncement="Working"
    >
      <DialogBackdrop className="dialog-backdrop" />
      <DialogContent className="dialog" initialFocus="content" finalFocus={finalFocus}>
        {texts && (
          <>
            <header>
              <DialogTitle className="dialog-title">{texts.title}</DialogTitle>
              <DialogDescription className="dialog-lead">{texts.description}</DialogDescription>
            </header>
            {texts.details && <div className="dialog-body">{texts.details}</div>}
            <footer className="dialog-answers">
              <DialogClose className="button">{texts.answers.length === 0 ? "Close" : "Cancel"}</DialogClose>
              {texts.answers.map(({ text, fallback }) => (
                <DialogClose className="button metal" key={text} action={() => onConfirm(fallback ?? false)}>
                  {text}
                </DialogClose>
              ))}
            </footer>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
