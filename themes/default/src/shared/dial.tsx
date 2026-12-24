import type { CSSProperties, ReactNode } from "react";
import "./dial.css";

/** A level in percent as a ring of chrome that fills. */
export function Dial({ percent, children }: { readonly percent: number; readonly children: ReactNode }) {
  return (
    <div className="dial" style={{ "--level": `${percent}%` } as CSSProperties}>
      <span className="ring" aria-hidden="true" />
      <output className="level">{children}</output>
    </div>
  );
}
