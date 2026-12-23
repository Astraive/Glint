// What every surface of the theme shares: the connection to Glint, the tokens
// that are in effect, and Escape.

import { connectGlint, type GlintClient } from "@glint/sdk";
import { GlintProvider } from "@glint/sdk/react";
import { type ReactNode, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./theme.css";

/** The stylesheet holds the theme's own tokens; the user's choice comes on top. */
async function applyTokens(glint: GlintClient): Promise<void> {
  const [tokens, context] = await Promise.all([
    glint.theme.tokens.get(),
    glint.theme.context.get(),
  ]);
  const { style, dataset } = document.documentElement;
  if (tokens.ok) {
    dataset.glintScheme = tokens.value.scheme;
    for (const [name, value] of Object.entries(tokens.value.values)) {
      style.setProperty(`--glint-${name.replaceAll(".", "-")}`, value);
    }
  }
  if (context.ok) {
    document.documentElement.lang = context.value.locale;
    if (context.value.reducedMotion) dataset.glintReducedMotion = "true";
  }
}

export function show(surface: ReactNode): void {
  const root = document.getElementById("root");
  if (!root) return;
  const glint = connectGlint();
  void applyTokens(glint);
  createRoot(root).render(
    <StrictMode>
      <GlintProvider client={glint}>{surface}</GlintProvider>
    </StrictMode>,
  );
}
