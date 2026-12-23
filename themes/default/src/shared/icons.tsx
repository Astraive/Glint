// Line drawings made for this theme. The text beside them says what they mean.

import type { ReactNode } from "react";

function Icon({ children }: { readonly children: ReactNode }) {
  return (
    <svg className="icon" viewBox="0 0 20 20" aria-hidden="true">
      {children}
    </svg>
  );
}

export const Sound = ({ muted }: { readonly muted: boolean }) => (
  <Icon>
    <path d="M3.5 8v4h2.8L10 15.2V4.8L6.3 8z" />
    {muted ? (
      <path d="m13 8 4 4m0-4-4 4" />
    ) : (
      <path d="M12.8 7.6a3.6 3.6 0 0 1 0 4.8M15 5.4a6.6 6.6 0 0 1 0 9.2" />
    )}
  </Icon>
);

export const Battery = ({ percent }: { readonly percent: number }) => (
  <Icon>
    <rect x="2.5" y="6" width="13" height="8" rx="2.2" />
    <path d="M17.5 8.8v2.4" />
    <rect className="fill" x="4.2" y="7.7" width={(9.6 * percent) / 100} height="4.6" rx="1" />
  </Icon>
);

export const Network = ({ online }: { readonly online: boolean }) => (
  <Icon>
    <circle cx="10" cy="10" r="6.8" />
    {online ? (
      <path d="M3.2 10h13.6M10 3.2c4 4 4 9.6 0 13.6M10 3.2c-4 4-4 9.6 0 13.6" />
    ) : (
      <path d="m5.2 5.2 9.6 9.6" />
    )}
  </Icon>
);

export const Search = () => (
  <Icon>
    <circle cx="8.8" cy="8.8" r="5" />
    <path d="m12.6 12.6 4 4" />
  </Icon>
);

export const Center = () => (
  <Icon>
    <path d="M3 6.5h8M15 6.5h2M3 13.5h2M9 13.5h8" />
    <circle cx="13" cy="6.5" r="2" />
    <circle cx="7" cy="13.5" r="2" />
  </Icon>
);

export const Calendar = () => (
  <Icon>
    <rect x="3" y="4.5" width="14" height="12.5" rx="2.4" />
    <path d="M3 8.6h14M7 2.8v3M13 2.8v3" />
  </Icon>
);

export const Spaces = () => (
  <Icon>
    <rect x="2.8" y="5" width="9" height="7" rx="1.8" />
    <path d="M14.5 8h.9a1.8 1.8 0 0 1 1.8 1.8v3.4a1.8 1.8 0 0 1-1.8 1.8H10a1.8 1.8 0 0 1-1.8-1.8" />
  </Icon>
);

export const Power = () => (
  <Icon>
    <path d="M10 3v6.5" />
    <path d="M6.2 5.4a6.6 6.6 0 1 0 7.6 0" />
  </Icon>
);
