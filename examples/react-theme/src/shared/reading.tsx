// What a surface says when the computer does not offer something, or the user
// has not allowed it. One place, so that every control says the same.
import type { BridgeError } from "@glint/sdk";

type Reading =
  | { readonly state: "loading" }
  | { readonly state: "ready" | "read-only" }
  | { readonly state: "permission-denied" | "unavailable"; readonly error: BridgeError };

/** `null` while there is something to show. */
export function missing(reading: Reading, what: string): string | null {
  switch (reading.state) {
    case "loading":
      return `Looking for ${what}…`;
    case "permission-denied":
      return `You have not allowed this theme to use ${what}.`;
    case "unavailable":
      return `This computer offers no ${what}.`;
    default:
      return null;
  }
}
