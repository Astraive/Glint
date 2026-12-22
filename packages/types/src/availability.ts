// GENERATED FILE - DO NOT EDIT.
// Source: serde wire tags in crates/glint-platform/src/capabilities.rs.
// Regenerate: GLINT_UPDATE_AVAILABILITY_TYPES=1 cargo test -p glint-platform --test availability_typegen

export const CAPABILITY_AVAILABILITY_STATES = [
  "supported",
  "read-only",
  "permission-required",
  "experimental",
] as const;

export const CAPABILITY_UNAVAILABLE_KINDS = [
  "unsupported-platform",
  "unsupported-session",
  "hardware-unavailable",
  "temporary-unavailable",
  "conflict",
  "not-advertised",
] as const;

export type CapabilityAvailability =
  | { readonly state: (typeof CAPABILITY_AVAILABILITY_STATES)[number] }
  | { readonly state: "unavailable"; readonly reason: { readonly kind: (typeof CAPABILITY_UNAVAILABLE_KINDS)[number]; readonly detail: string } };
