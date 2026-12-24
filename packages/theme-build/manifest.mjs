// The checks of glint.json that a build starts with: the same as the host's, from
// the TypeScript mirror of its parser (SRF-006).
//
// The mirror is TypeScript. Node.js runs that by itself, but not below
// node_modules, where this package is when it was installed; there the types are
// taken out here.
import { readFileSync } from "node:fs";
import { registerHooks, stripTypeScriptTypes } from "node:module";
import { fileURLToPath } from "node:url";

const schema = new URL("./schema/", import.meta.url).href;
registerHooks({
  load(url, context, next) {
    if (!url.startsWith(schema)) return next(url, context);
    return {
      format: "module",
      shortCircuit: true,
      source: stripTypeScriptTypes(readFileSync(fileURLToPath(url), "utf8")),
    };
  },
});

export const { validateThemeManifestWithSurfaces } = await import("@glint/theme-schema");
