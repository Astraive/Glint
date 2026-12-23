// The one dialog of the manager: it asks before something changes. Closing it
// changes nothing.

import {
  Dialog,
  DialogBackdrop,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@ui-sdk/react/dialog";
import { type ReactNode, useRef } from "react";

export interface Answer {
  text: string;
  act: () => Promise<void>;
}

export interface Ask {
  title: string;
  description: string;
  details?: ReactNode;
  /** One of several to pick, above the closing button. */
  choices?: Answer[];
  /** The answers besides closing; the last one is the usual one. */
  answers: Answer[];
}

export interface AskDialogProps {
  ask: Ask | null;
  onDismiss: () => void;
  finalFocus: () => HTMLElement | null;
}

export function AskDialog({ ask, onDismiss, finalFocus }: AskDialogProps) {
  // The last question stays readable while the dialog closes.
  const last = useRef<Ask | null>(null);
  if (ask !== null) last.current = ask;
  const shown = ask ?? last.current;
  return (
    <Dialog
      open={ask !== null}
      onOpenChange={(open, details) => {
        // An answer closes the question itself, once it is carried out.
        if (!open && details.reason !== "action") onDismiss();
      }}
      pendingAnnouncement="Working"
    >
      <DialogBackdrop className="dialog-backdrop" />
      <DialogContent className="dialog" initialFocus="content" finalFocus={finalFocus}>
        {shown && (
          <>
            <header>
              <DialogTitle className="dialog-title">{shown.title}</DialogTitle>
              <DialogDescription className="dialog-lead">{shown.description}</DialogDescription>
            </header>
            {(shown.details || shown.choices) && (
              <div className="dialog-body">
                {shown.details}
                {shown.choices && (
                  <ul className="choices">
                    {shown.choices.map(({ text, act }) => (
                      <li key={text}>
                        <DialogClose className="button choice" action={act}>
                          {text}
                        </DialogClose>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            )}
            <footer className="dialog-answers">
              <DialogClose className="button">
                {shown.answers.length === 0 && !shown.choices?.length ? "Close" : "Cancel"}
              </DialogClose>
              {shown.answers.map(({ text, act }) => (
                <DialogClose className="button metal" key={text} action={act}>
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
