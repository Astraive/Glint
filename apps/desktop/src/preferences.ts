// The manager's saved preferences: colour scheme and motion, kept per user in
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
