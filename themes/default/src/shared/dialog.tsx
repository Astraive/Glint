import { useGlint } from "@glint/sdk/react";
import { type ReactNode, useEffect, useRef } from "react";

const REACHABLE =
  'button:not(:disabled), input:not(:disabled), [href], [tabindex]:not([tabindex="-1"])';

/**
 * A surface that opens over the desktop. Escape closes it, and Tab stays inside:
 * the page has nothing else, and the focus must not get lost at its end.
 */
export function Dialog({
  id,
  label,
  describedBy,
  className,
  children,
}: {
  readonly id: "launcher" | "control-center" | "calendar" | "workspace-switcher" | "power-menu";
  readonly label: string;
  /** The ID of a text to read with the name when the dialog opens. */
  readonly describedBy?: string | undefined;
  readonly className: string;
  readonly children: ReactNode;
}) {
  const glint = useGlint();
  const dialog = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // On the document, so Escape also works before anything has the focus.
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void glint.surfaces.close(id);
        return;
      }
      if (event.key !== "Tab") return;
      const reachable = dialog.current?.querySelectorAll<HTMLElement>(REACHABLE) ?? [];
      const [first, last] = [reachable[0], reachable[reachable.length - 1]];
      const from = event.shiftKey ? first : last;
      const to = event.shiftKey ? last : first;
      if (to && document.activeElement === from) {
        event.preventDefault();
        to.focus();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [glint, id]);
  return (
    <div
      ref={dialog}
      role="dialog"
      aria-modal="true"
      aria-label={label}
      aria-describedby={describedBy}
      className={`dialog ${className}`}
    >
      {children}
    </div>
  );
}
