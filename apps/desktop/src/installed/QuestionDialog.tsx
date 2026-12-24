// The questions before something changes: what a package is and asks for
// before it is installed or used (MGR-004), what an update changes (MGR-006), and
// what removing a theme does to the profiles that use it (INS-009).

import { Toggle } from "@ui-sdk/react/toggle";
import type { ReactNode } from "react";
import { AskDialog } from "../AskDialog.tsx";
import { claimed } from "../claimed.ts";
import type { InstalledTheme, ThemeReview } from "../ipc.ts";
import type { Question } from "./model.ts";
import { incompatibility } from "../states.ts";
import { UpdateDetails } from "./UpdateDetails.tsx";
import { isDownload, nameWarning, permissionViews, platformWarning, removalOf, reviewFacts, revokeText, sourceNote } from "./words.ts";

/** Everything the review says. Text only: nothing of the package is rendered. */
export function ReviewDetails({ review, official = false }: { review: ThemeReview; official?: boolean }) {
  const permissions = permissionViews(review);
  const warnings = [incompatibility(review), platformWarning(review), nameWarning(review, official)].filter((text) => text !== null);
  return (
    <>
      {review.description && <p className="review-words">“{claimed(review.description, 600)}”</p>}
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
  answers: { text: string; fallback?: boolean; disabled?: boolean }[];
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

/** What the details of a question can do besides its answers. */
export interface QuestionActions {
  onAllow?: (permission: string, yes: boolean) => void;
  onRead?: (yes: boolean) => void;
  onCompare?: () => void;
}

function updateTexts(question: Extract<Question, { kind: "update" }>, { onAllow, onCompare }: QuestionActions): Texts {
  const { offer, update, allowed } = question;
  const { from, to, added } = update;
  const back = offer === null;
  const name = claimed(to.name);
  const blocked = incompatibility(to) !== null;
  return {
    title: back ? `Go back to ${name} ${to.version}?` : `Update ${name} to ${to.version}?`,
    description: blocked
      ? `It cannot be used on this system, so ${from.version} stays.`
      : `You have ${from.version}. Nothing changes before you say so${back ? "" : `, and if you say no, ${from.version} stays in use`}.`,
    details: <UpdateDetails update={update} back={back} official={offer?.official ?? false} allowed={allowed} onAllow={onAllow} onCompare={back ? undefined : onCompare} />,
    answers: blocked ? [] : [{ text: back ? `Go back to ${to.version}` : `Update to ${to.version}`, disabled: added.some((id) => !allowed.includes(id)) }],
  };
}

/** Where a download is from, and that the user knows what it asks for. */
function Disclosure({ question, onRead }: { question: Extract<Question, { kind: "install" }>; onRead: QuestionActions["onRead"] }) {
  const { review, offer, read } = question;
  return (
    <>
      <p>{sourceNote(review, offer.official ?? false)}</p>
      <ReviewDetails review={review} official={offer.official ?? false} />
      {mustRead(question) && (
        <div className="section-actions">
          <Toggle className="button quiet" pressed={read ?? false} onPressedChange={(yes) => onRead?.(yes)}>
            I have read what it asks for
          </Toggle>
        </div>
      )}
    </>
  );
}

/** A download that asks for something is only installed once the user saw what. */
function mustRead({ review }: Extract<Question, { kind: "install" }>): boolean {
  return isDownload(review) && review.permissions.length > 0;
}

/** The words of a question; `null` closes the dialog. */
export function questionTexts(question: Question, actions: QuestionActions = {}): Texts {
  if (question.kind === "remove") return removalTexts(question.theme);
  if (question.kind === "update") return updateTexts(question, actions);
  const { review } = question;
  const name = claimed(review.name);
  if (question.kind === "use") {
    const details = <ReviewDetails review={review} />;
    if (incompatibility(review) !== null) {
      return { title: `${name} cannot be used here`, description: "It stays installed, and the theme in use does not change.", details, answers: [] };
    }
    return {
      title: `Use ${name}?`,
      description: `It becomes the theme of the profile ${review.profile_id}. You can change back at any time.`,
      details,
      answers: [{ text: "Use this theme" }],
    };
  }
  return {
    title: review.installed ? `${name} is installed already` : `Install ${name}?`,
    description: review.installed
      ? "This is the same package. Installing it again only repairs damaged files."
      : "It is added to your themes. The theme in use does not change.",
    details: <Disclosure question={question} onRead={actions.onRead} />,
    answers: [{ text: review.installed ? "Install again" : "Install", ...(mustRead(question) ? { disabled: !question.read } : {}) }],
  };
}

export interface QuestionDialogProps extends QuestionActions {
  question: Question | null;
  onConfirm: (fallback: boolean) => Promise<void>;
  onDismiss: () => void;
  finalFocus: () => HTMLElement | null;
}

export function QuestionDialog({ question, onConfirm, onDismiss, finalFocus, ...actions }: QuestionDialogProps) {
  const texts = question === null ? null : questionTexts(question, actions);
  return (
    <AskDialog
      ask={
        texts && {
          ...texts,
          answers: texts.answers.map(({ text, fallback, disabled }) => ({ text, disabled: disabled ?? false, act: () => onConfirm(fallback ?? false) })),
        }
      }
      onDismiss={onDismiss}
      finalFocus={finalFocus}
    />
  );
}
