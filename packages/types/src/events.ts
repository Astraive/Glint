// GENERATED FILE - DO NOT EDIT.
// Source: crates/glint-events/src/model.rs (provider events, COR-004).
// Regenerate: GLINT_UPDATE_EVENT_TYPES=1 cargo test -p glint-events --test typegen

export const EVENT_TOPICS = [
  "audio",
  "battery",
  "brightness",
  "clock",
  "network",
  "workspaces",
] as const;
export type EventTopic = (typeof EVENT_TOPICS)[number];

/** Normalized SDK topic projections. No native identifiers. */
export type EventReading =
  | { readonly topic: "audio"; readonly percent: number; readonly muted: boolean }
  | { readonly topic: "battery"; readonly percent: number; readonly charging: boolean }
  | { readonly topic: "brightness"; readonly percent: number }
  | { readonly topic: "clock"; readonly unixSeconds: number }
  | { readonly topic: "network"; readonly online: boolean }
  | { readonly topic: "workspaces"; readonly active: number; readonly count: number };

/** COR-004 watermark and latest reading per observed topic. */
export interface EventSnapshot {
  readonly sequence: number;
  readonly values: readonly EventReading[];
}

export type EventDelivery =
  | { readonly type: "snapshot"; readonly snapshot: EventSnapshot }
  | { readonly type: "update"; readonly sequence: number; readonly event: EventReading };
