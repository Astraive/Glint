import type { CapabilityAvailability, CapabilityId, EventTopic } from "@glint/types";

/**
 * The capability a host asks for before it answers. The host decides; the SDK
 * uses the same table to disable a control before the user tries it. The Rust
 * bridge is checked against it (`tests/bridge-fixtures`).
 */
export const TOPIC_CAPABILITIES = {
  audio: "system.audio.read",
  battery: "system.battery.read",
  brightness: "system.brightness.read",
  clock: null,
  network: "system.network.read",
  workspaces: "desktop.workspaces.read",
} as const satisfies Record<EventTopic, CapabilityId | null>;

export const WRITE_CAPABILITIES = {
  "system.audio.set": "system.audio.write",
  "desktop.workspaces.switch": "desktop.workspaces.switch",
  "system.brightness.set": "system.brightness.write",
  "system.power.sleep": "system.power.sleep",
  "system.power.shutdown": "system.power.shutdown",
} as const satisfies Record<string, CapabilityId>;

/** What a control may do with a capability in this state. */
export function access(
  availability: CapabilityAvailability,
): "write" | "read" | "permission-denied" | "unavailable" {
  switch (availability.state) {
    case "supported":
    case "experimental":
      return "write";
    case "read-only":
      return "read";
    case "permission-required":
      return "permission-denied";
    case "unavailable":
      return "unavailable";
  }
}
