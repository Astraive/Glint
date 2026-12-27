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
import { type ReactNode, useEffect, useRef } from "react";

export interface Answer {
  /** Tells it apart from the others; its text when left out. */
  key?: string;
  text: string;
  act: () => Promise<void>;
  /** Not to be pressed yet; the details say what is missing. */
  disabled?: boolean;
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

/** Text that needs scrolling can have the focus, so that the arrow keys scroll it. */
function reachable(body: HTMLElement | null) {
  if (body === null || typeof ResizeObserver === "undefined") return;
  const resize = new ResizeObserver(() => {
    if (body.scrollHeight > body.clientHeight) body.tabIndex = 0;
    else body.removeAttribute("tabindex");
  });
  resize.observe(body);
  return () => resize.disconnect();
}

export function AskDialog({ ask, onDismiss, finalFocus }: AskDialogProps) {
  // The last question stays readable while the dialog closes.
  const last = useRef<Ask | null>(null);
  if (ask !== null) last.current = ask;
  const shown = ask ?? last.current;

  // One question can lead to the next. What was pressed is gone then, so the
  // new one is read from its start.
  const top = useRef<HTMLElement>(null);
  const asked = useRef<string | null>(null);
  const title = ask?.title ?? null;
  useEffect(() => {
    if (title !== null && asked.current !== null && asked.current !== title) top.current?.focus();
    asked.current = title;
  }, [title]);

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
            <header ref={top} tabIndex={-1}>
              <DialogTitle className="dialog-title">{shown.title}</DialogTitle>
              <DialogDescription className="dialog-lead">{shown.description}</DialogDescription>
            </header>
            {(shown.details || shown.choices) && (
              <section
                className="dialog-body"
                key={shown.title}
                ref={reachable}
                aria-label="Details"
              >
                {shown.details}
                {shown.choices && (
                  <ul className="choices">
                    {shown.choices.map(({ key, text, act }) => (
                      <li key={key ?? text}>
                        <DialogClose className="button choice" action={act}>
                          {text}
                        </DialogClose>
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            )}
            <footer className="dialog-answers">
              <DialogClose className="button">
                {shown.answers.length === 0 && !shown.choices?.length ? "Close" : "Cancel"}
              </DialogClose>
              {shown.answers.map(({ text, act, disabled }) => (
                <DialogClose className="button metal" key={text} action={act} disabled={disabled ?? false}>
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
