import { connectGlint } from "@glint/sdk";
import { GlintProvider } from "@glint/sdk/react";
import type { ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "./theme.css";

export function show(surface: ReactNode): void {
  const root = document.getElementById("root");
  if (!root) return;
  createRoot(root).render(<GlintProvider client={connectGlint()}>{surface}</GlintProvider>);
}
