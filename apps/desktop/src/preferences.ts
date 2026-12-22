// The manager's saved preferences: colour scheme, motion and whether the
// welcome page was seen, kept per user in
// the webview's local storage. Preferences puts the choice on
// <html data-color-scheme>, and brand.css resolves every colour from it.

import { createColorScheme, createLocalStorage, createPreference } from "@ui-sdk/core";

export const colorScheme = createColorScheme({
  global: true,
  storage: createLocalStorage("glint-manager-color-scheme"),
});

/**
 * The user's own switch for animation, on <html data-motion>. "off" stills
 * the backdrop and every transition; the system's reduced motion setting
 * does the same whatever is saved here.
 */
export const motion = createPreference({
  values: ["on", "off"],
  defaultValue: "on",
  attribute: "data-motion",
  global: true,
  storage: createLocalStorage("glint-manager-motion"),
});

/** "new" until the user has seen what Glint found on this computer (MGR-011). */
export const welcome = createPreference({
  values: ["new", "seen"],
  defaultValue: "new",
  attribute: "data-welcome",
  global: true,
  storage: createLocalStorage("glint-manager-welcome"),
});
