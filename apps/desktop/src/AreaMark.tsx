// A small line drawing per area, a sketch of the sculpture the backdrop
// shows there. Decoration: the tab's own text names it.

import type { ReactNode } from "react";

const MARKS: Record<string, ReactNode> = {
  home: (
    <>
      <path d="M4.6 14.2A7 7 0 0 1 14.2 4.6Z" />
      <path d="M5.8 15.4A7 7 0 0 0 15.4 5.8Z" />
    </>
  ),
  discover: (
    <>
      <circle cx="7.2" cy="8.4" r="4" />
      <circle cx="14.4" cy="12.6" r="2.8" />
      <circle cx="14.6" cy="4.6" r="1.3" />
      <circle cx="6.6" cy="16.2" r="1.3" />
    </>
  ),
  installed: (
    <>
      <ellipse cx="10" cy="5" rx="4.4" ry="1.9" />
      <ellipse cx="10" cy="9.7" rx="6" ry="2.2" />
      <ellipse cx="10" cy="14.8" rx="7.4" ry="2.5" />
    </>
  ),
  customize: (
    <>
      <path d="M6 2.8c0 5 8 5 8 9.2 0 2-1.4 3.6-3 5.2" />
      <path d="M14 2.8c0 5-8 5-8 9.2 0 2 1.4 3.6 3 5.2" />
      <path d="M6 2.8h8" />
    </>
  ),
  preview: (
    <>
      <rect x="2.6" y="4" width="14.8" height="12" rx="3.2" />
      <circle cx="12.4" cy="11.4" r="2.6" />
    </>
  ),
  integrations: (
    <>
      <circle cx="7.2" cy="10" r="4.6" />
      <circle cx="12.8" cy="10" r="4.6" />
    </>
  ),
  developer: (
    <>
      <circle cx="10" cy="10" r="7" />
      <path d="M3.2 8.4c3-2.4 4.4 2.4 7 0s4-1.6 6.4-.4M3.8 13c3-2 4 2 6.6.2s3.8-1.4 5.4-.6" />
    </>
  ),
  settings: (
    <>
      <circle cx="10" cy="10" r="1.5" />
      <circle cx="10" cy="10" r="4.2" />
      <ellipse cx="10" cy="10" rx="7.6" ry="3" transform="rotate(-24 10 10)" />
    </>
  ),
};

export function AreaMark({ area }: { area: string }) {
  return (
    <svg viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      {MARKS[area]}
    </svg>
  );
}
