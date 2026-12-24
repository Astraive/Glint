// The signs of a state. Each has a shape of its own, so that nothing depends on
// a color (ADR 0022); the word beside it says the same.

import type { ReactNode } from "react";
import "./signs.css";

export type State = "success" | "warning" | "danger" | "info";

export const STATE_WORDS: Record<State, string> = {
  success: "Done",
  warning: "Attention",
  danger: "Urgent",
  info: "Note",
};

const SIGNS: Record<State, ReactNode> = {
  success: (
    <>
      <circle cx="10" cy="10" r="7" />
      <path d="m6.8 10.3 2.2 2.2 4.2-4.8" />
    </>
  ),
  warning: (
    <>
      <path d="M10 3 17.4 16H2.6z" />
      <path d="M10 8v3.6M10 13.8v.1" />
    </>
  ),
  danger: (
    <>
      <path d="M7 3h6l4 4v6l-4 4H7l-4-4V7z" />
      <path d="M10 6.4v4.4M10 13.6v.1" />
    </>
  ),
  info: (
    <>
      <rect x="3.4" y="3.4" width="13.2" height="13.2" rx="3" />
      <path d="M10 9.4v4M10 6.6v.1" />
    </>
  ),
};

export function Sign({ state }: { readonly state: State }) {
  return (
    <svg className="icon" viewBox="0 0 20 20" aria-hidden="true">
      {SIGNS[state]}
    </svg>
  );
}
