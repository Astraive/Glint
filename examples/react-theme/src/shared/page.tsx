import { connectGlint } from "@glint/sdk";
import { GlintProvider, useGlint } from "@glint/sdk/react";
import { type ReactNode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import "./theme.css";

export function show(surface: ReactNode): void {
  const root = document.getElementById("root");
  if (!root) return;
  createRoot(root).render(<GlintProvider client={connectGlint()}>{surface}</GlintProvider>);
}

/** Closes a surface that opens over the desktop when the user presses Escape. */
export function useEscape(id: "launcher" | "control-center"): void {
  const glint = useGlint();
  useEffect(() => {
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") void glint.surfaces.close(id);
    };
    document.addEventListener("keydown", close);
    return () => document.removeEventListener("keydown", close);
  }, [glint, id]);
}
