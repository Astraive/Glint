#!/usr/bin/env node
// `glint theme build` (CRT-002): turns src/<folder>/index.html of each surface
// into dist/<folder>/index.html with hashed scripts and styles beside it, writes
// dist/entrypoints.json and points the surfaces in glint.json at the result.
//
//   glint-theme-build [THEME] [--check]
//
// It prints one line of JSON. `--check` builds to a temporary folder and fails
// when dist/ holds something else. The theme's own Vite configuration is not
// read, so every theme is built the same way and by nothing but this file.
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, posix, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { lintBaseline } from "@glint/theme-schema/baseline";
import { build } from "vite";
import { validateThemeManifestWithSurfaces } from "./manifest.mjs";

const TOKENS_CSS = "virtual:glint/tokens.css";
const REMOTE = /^(?:[a-z][a-z0-9+.-]*:)?\/\//i;

export class BuildError extends Error {
  constructor(code, message, pointer) {
    super(message);
    this.code = code;
    this.pointer = pointer;
  }
}

const slashes = (path) => path.split(sep).join("/");

function readJson(path, what) {
  let text;
  try {
    text = readFileSync(path, "utf8");
  } catch {
    throw new BuildError("GLINT_BUILD_NO_THEME", `there is no ${what} at ${path}`);
  }
  try {
    return { text, value: JSON.parse(text) };
  } catch (error) {
    throw new BuildError("GLINT_BUILD_INVALID_JSON", `${what} is not valid JSON: ${error.message}`);
  }
}

/** Which surfaces are built, from where and to where. */
export function planSurfaces(theme, manifest) {
  const surfaces = [];
  const kept = [];
  for (const [id, surface] of Object.entries(manifest.surfaces ?? {})) {
    const entry = surface?.entry;
    const folder = /^(?:src|dist)\/([\w.-]+)\/index\.html$/.exec(entry ?? "")?.[1];
    if (folder === undefined) {
      // A page that is written by hand and packed as it is.
      if (typeof entry !== "string" || !existsSync(join(theme, entry))) {
        throw new BuildError(
          "GLINT_BUILD_NO_ENTRY",
          `surface ${id}: ${entry} does not exist. Its page belongs in src/<folder>/index.html`,
        );
      }
      kept.push(id);
      continue;
    }
    const source = `src/${folder}/index.html`;
    if (!existsSync(join(theme, source))) {
      throw new BuildError("GLINT_BUILD_NO_ENTRY", `surface ${id}: ${source} does not exist`);
    }
    surfaces.push({ id, folder, entry, source, html: `dist/${folder}/index.html` });
  }
  if (surfaces.length === 0) {
    throw new BuildError(
      "GLINT_BUILD_NOTHING_TO_BUILD",
      "no surface has its page in src/. A theme of finished pages needs no build",
    );
  }
  return { surfaces, kept };
}

/** What stands in for the status colours that a theme does not define (ADR 0022). */
const STATUS_FALLBACKS = Object.fromEntries(
  ["success", "warning", "danger", "info"].flatMap((state) => [
    [`status.${state}.fill`, "accent.default"],
    [`status.${state}.on-fill`, "text.on-accent"],
    [`status.${state}.text`, "text.primary"],
  ]),
);

/** The custom properties of docs/architecture/design-tokens.md. */
export function tokensToCss({ colorSchemes, tokens }) {
  const property = (name) => `--glint-${name.replaceAll(".", "-")}`;
  const block = (selector, entries, scheme) =>
    `${selector}{${scheme ? `color-scheme:${scheme};` : ""}${entries
      .map(([name, value]) => `${property(name)}:${value}`)
      .join(";")}}\n`;
  const first = colorSchemes.dark ? "dark" : "light";
  const second = first === "dark" && colorSchemes.light ? "light" : undefined;
  const colors = (scheme) => {
    const own = colorSchemes[scheme];
    const rest = Object.entries(STATUS_FALLBACKS).filter(([name]) => !(name in own));
    return [...Object.entries(own), ...rest.map(([name, other]) => [name, own[other]])];
  };
  const still = Object.keys(tokens)
    .filter((name) => name.startsWith("motion.duration."))
    .map((name) => [name, "0ms"]);
  let css = block(":root", [...colors(first), ...Object.entries(tokens)], first);
  if (second) {
    const other = block(":root:not([data-glint-scheme])", colors(second), second);
    css += `@media (prefers-color-scheme:${second}){${other}}\n`;
    css += block(`:root[data-glint-scheme="${second}"]`, colors(second), second);
  }
  css += `@media (prefers-reduced-motion:reduce){${block(":root", still)}}\n`;
  return css + block(':root[data-glint-reduced-motion="true"]', still);
}

/** Notes what each of the theme's own files uses outside the browser baseline. */
function baselinePlugin(theme, warnings) {
  return {
    name: "glint-baseline",
    enforce: "pre",
    transform(code, id) {
      const path = id.split("?")[0];
      const file = slashes(relative(theme, path));
      if (id.startsWith("\0") || file.startsWith("..") || /(^|\/)(node_modules|vendor)\//.test(file)) {
        return undefined;
      }
      const language = /\.css$/.test(path) ? "css" : /\.[cm]?[jt]sx?$/.test(path) ? "js" : undefined;
      if (language) warnings.push(...lintBaseline(code, { file, language }));
      return undefined;
    },
  };
}

/** The package a bundled module belongs to. */
function packageOf(module) {
  const path = module.split("?")[0];
  if (module.startsWith("\0") || !existsSync(path)) return undefined;
  for (let folder = dirname(path); ; folder = dirname(folder)) {
    const file = join(folder, "package.json");
    if (existsSync(file)) {
      const { name, version, license } = JSON.parse(readFileSync(file, "utf8"));
      if (name) return { name, version, license, folder };
    }
    if (dirname(folder) === folder) return undefined;
  }
}

/** Third-party code in a theme keeps its license with it. */
function notices(modules) {
  const packages = new Map();
  for (const module of modules) {
    const found = packageOf(module);
    // Vite writes paths with a slash on Windows too.
    // Installed packages only; the theme and the SDK beside it are not third parties.
    if (!found?.folder.split(/[\\/]/).includes("node_modules")) continue;
    packages.set(`${found.name} ${found.version}`, found);
  }
  if (packages.size === 0) return undefined;
  const parts = [...packages].sort(([a], [b]) => (a < b ? -1 : 1)).map(([title, { license, folder }]) => {
    const file = readdirSync(folder).find((name) => /^licen[cs]e(\.|$)/i.test(name));
    if (!file) {
      throw new BuildError("GLINT_BUILD_NO_LICENSE", `${title} has no license file to include`);
    }
    const text = readFileSync(join(folder, file), "utf8").replaceAll("\r\n", "\n").trim();
    return `${title} (${license})\n\n${text}\n`;
  });
  return `The scripts in this folder contain:\n\n${parts.join("\n---\n\n")}`;
}

/** Every file a page loads, from its HTML and the imports of its scripts. */
function filesOf(html, chunks, text) {
  const files = new Set([html]);
  const visit = (name) => {
    if (files.has(name)) return;
    files.add(name);
    const chunk = chunks.get(name);
    if (!chunk) return;
    for (const file of [
      ...chunk.imports,
      ...chunk.dynamicImports,
      ...(chunk.viteMetadata?.importedCss ?? []),
      ...(chunk.viteMetadata?.importedAssets ?? []),
    ]) {
      visit(file);
    }
  };
  for (const [, url] of text.matchAll(/(?:src|href)="([^"#]+)"/g)) {
    if (REMOTE.test(url)) {
      throw new BuildError("GLINT_BUILD_REMOTE_IMPORT", `${html} loads ${url} from the network`);
    }
    visit(posix.join(posix.dirname(html), url));
  }
  return [...files].sort();
}

/**
 * Builds a theme.
 * @param {string} folder the theme, with its glint.json
 * @param {string} [out] the folder that gets the files of `dist/`
 */
export async function buildTheme(folder, out) {
  // Vite compares real paths, and a temporary folder is often behind a link.
  const theme = realpathSync(resolve(folder));
  const { text: manifestText, value: manifest } = readJson(join(theme, "glint.json"), "glint.json");
  // What the host would refuse is refused here, before anything is written.
  const checked = validateThemeManifestWithSurfaces(manifestText);
  if (!checked.ok) {
    const { code, message, pointer } = checked.error;
    throw new BuildError(code, `glint.json: ${message}`, pointer);
  }
  const { surfaces, kept } = planSurfaces(theme, manifest);
  const target = out ?? join(theme, "dist");
  const root = join(theme, "src");
  const warnings = [];

  // `import "virtual:glint/tokens.css"` is the theme's tokens as custom
  // properties. A real file, because an `@import` in CSS reads from the disk.
  const scratch = realpathSync(mkdtempSync(join(tmpdir(), "glint-tokens-")));
  const tokensFile = join(scratch, "tokens.css");
  let result;
  try {
    const hasTokens = typeof manifest.tokens === "string";
    if (hasTokens) {
      const { value } = readJson(join(theme, manifest.tokens), "tokens file");
      writeFileSync(tokensFile, tokensToCss(value));
    }
    result = await build({
      root,
      configFile: false,
      envFile: false,
      publicDir: false,
      logLevel: "silent",
      // Relative, so a page also works from a folder and not only from glint://.
      base: "./",
      oxc: { jsx: { runtime: "automatic", development: false } },
      resolve: { alias: hasTokens ? { [TOKENS_CSS]: tokensFile } : {} },
      plugins: [baselinePlugin(theme, warnings)],
      build: {
        write: false,
        target: "es2024",
        // The theme CSP allows neither inline scripts nor data: outside images.
        assetsInlineLimit: 0,
        modulePreload: { polyfill: false },
        rollupOptions: {
          input: Object.fromEntries(surfaces.map(({ folder: name, source }) => [name, join(theme, source)])),
          output: {
            entryFileNames: "scripts/[name]-[hash].js",
            chunkFileNames: "scripts/[name]-[hash].js",
            assetFileNames: "assets/[name]-[hash][extname]",
          },
        },
      },
    });
  } catch (error) {
    if (error instanceof BuildError) throw error;
    const message = String(error.message ?? error);
    if (typeof manifest.tokens !== "string" && message.includes(TOKENS_CSS)) {
      throw new BuildError("GLINT_BUILD_NO_TOKENS", 'glint.json names no "tokens" file');
    }
    throw new BuildError("GLINT_BUILD_FAILED", message);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }

  const { output } = Array.isArray(result) ? result[0] : result;
  const files = new Map();
  const chunks = new Map();
  for (const item of output) {
    if (item.type === "chunk") chunks.set(item.fileName, item);
    files.set(item.fileName, item.type === "chunk" ? item.code : item.source);
  }
  for (const [name, chunk] of chunks) {
    for (const file of [...chunk.imports, ...chunk.dynamicImports]) {
      if (!files.has(file)) {
        throw new BuildError(
          "GLINT_BUILD_REMOTE_IMPORT",
          `${name} imports ${file}, which is not part of the theme`,
        );
      }
    }
  }
  for (const name of files.keys()) {
    if (name.split("/").includes("node_modules")) {
      throw new BuildError("GLINT_BUILD_NODE_MODULES", `${name} was copied from node_modules`);
    }
  }

  const entrypoints = {};
  for (const { id, folder: name, html } of surfaces) {
    const page = `${name}/index.html`;
    const text = files.get(page);
    if (text === undefined) {
      throw new BuildError("GLINT_BUILD_FAILED", `the page of surface ${id} was not built`);
    }
    entrypoints[id] = {
      html,
      files: filesOf(page, chunks, String(text)).map((file) => `dist/${file}`),
    };
  }
  files.set("entrypoints.json", `${JSON.stringify({ version: 1, entrypoints }, null, 2)}\n`);
  const thirdParty = notices([...chunks.values()].flatMap((chunk) => chunk.moduleIds).filter((id) => !id.startsWith(slashes(tokensFile))));
  if (thirdParty) files.set("THIRD-PARTY.txt", thirdParty);

  rmSync(target, { recursive: true, force: true });
  for (const [name, content] of files) {
    mkdirSync(dirname(join(target, name)), { recursive: true });
    writeFileSync(join(target, name), content);
  }

  // Only the entries change; the author's formatting stays.
  let rewritten = manifestText;
  for (const { entry, html } of surfaces) {
    if (entry !== html) rewritten = rewritten.replaceAll(JSON.stringify(entry), JSON.stringify(html));
  }
  if (!out && rewritten !== manifestText) writeFileSync(join(theme, "glint.json"), rewritten);

  return {
    surfaces: Object.keys(entrypoints),
    kept,
    files: files.size,
    warnings: warnings.sort((a, b) => (a.message < b.message ? -1 : 1)),
  };
}

function contents(folder) {
  if (!existsSync(folder)) return new Map();
  return new Map(
    readdirSync(folder, { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => join(entry.parentPath, entry.name))
      .map((path) => [slashes(relative(folder, path)), readFileSync(path)])
      .sort(([a], [b]) => (a < b ? -1 : 1)),
  );
}

/** Whether `dist/` is what the sources give now. */
async function check(theme) {
  const out = join(mkdtempSync(join(tmpdir(), "glint-build-")), "dist");
  try {
    const report = await buildTheme(theme, out);
    const [built, kept] = [contents(out), contents(join(theme, "dist"))];
    const changed = [...new Set([...built.keys(), ...kept.keys()])].filter(
      (name) => !(built.has(name) && kept.has(name) && built.get(name).equals(kept.get(name))),
    );
    if (changed.length > 0) {
      // Somebody who cannot build it here can take it from the log.
      const text = JSON.stringify([...built].map(([name, bytes]) => [name, bytes.toString("base64")]));
      console.error(`dist.json.gz.base64: ${gzipSync(text, { level: 9 }).toString("base64")}`);
      throw new BuildError("GLINT_BUILD_STALE", `dist/ is not up to date: ${changed.join(", ")}`);
    }
    return report;
  } finally {
    rmSync(dirname(out), { recursive: true, force: true });
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const theme = args.find((arg) => !arg.startsWith("--")) ?? ".";
  try {
    const report = args.includes("--check") ? await check(theme) : await buildTheme(theme);
    console.log(JSON.stringify(report));
  } catch (error) {
    const code = error instanceof BuildError ? error.code : "GLINT_BUILD_FAILED";
    console.log(JSON.stringify({ error: { code, pointer: error.pointer, message: String(error.message ?? error) } }));
    process.exitCode = 1;
  }
}
