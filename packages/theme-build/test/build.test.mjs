// CRT-002 at the level of the tool. `glint theme build` itself is tested in
// apps/cli/tests/theme_build.rs.
import assert from "node:assert/strict";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { buildTheme, tokensToCss } from "../build.mjs";

const work = mkdtempSync(join(tmpdir(), "glint-theme-build-"));
after(() => rmSync(work, { recursive: true, force: true }));

const TOKENS = readFileSync(
  fileURLToPath(new URL("../../../themes/default/theme/tokens.json", import.meta.url)),
  "utf8",
);
const page = (script) =>
  `<!doctype html><html lang="en"><head><title>T</title></head><body><script type="module" src="${script}"></script></body></html>`;

const ABOUT = `"schemaVersion": 1, "kind": "theme", "id": "dev.example.build", "name": "Build", "version": "1.0.0",
  "author": { "name": "Fixture Author" }, "license": "MIT",
  "compatibility": { "glint": ">=0.0.0", "platforms": ["windows"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },`;

let count = 0;
function theme(files) {
  const folder = join(work, `theme-${++count}`);
  const all = {
    "glint.json": `{
  ${ABOUT}
  "tokens": "theme/tokens.json",
  "surfaces": {
    "panel": { "entry": "src/panel/index.html" },
    "launcher":   { "entry": "dist/launcher/index.html" }
  }
}
`,
    "theme/tokens.json": TOKENS,
    "src/panel/index.html": page("./main.ts"),
    "src/panel/main.ts":
      'import "../shared.css"; import { name } from "../shared.ts"; const x: string = name("panel"); document.title = x;',
    "src/launcher/index.html": page("./main.ts"),
    "src/launcher/main.ts":
      'import "../shared.css"; import { name } from "../shared.ts"; document.title = name("launcher");',
    "src/shared.ts": "export function name(of: string): string { return \"Glint \".concat(of); }",
    "src/shared.css": '@import "virtual:glint/tokens.css"; body { color: var(--glint-text-primary); }',
    ...files,
  };
  for (const [name, text] of Object.entries(all)) {
    mkdirSync(dirname(join(folder, name)), { recursive: true });
    writeFileSync(join(folder, name), text);
  }
  return folder;
}

const read = (folder, name) => readFileSync(join(folder, name), "utf8");

test("each surface gets a page, and the manifest and entrypoints.json point at it", async () => {
  const folder = theme();
  const report = await buildTheme(folder);
  assert.deepEqual(report.surfaces, ["panel", "launcher"]);
  assert.deepEqual(report.warnings, []);
  // Only the entry changed; the odd spacing is the author's.
  const manifest = read(folder, "glint.json");
  assert.ok(manifest.includes('"panel": { "entry": "dist/panel/index.html" }'));
  assert.ok(manifest.includes('"launcher":   { "entry": "dist/launcher/index.html" }'));

  const { entrypoints } = JSON.parse(read(folder, "dist/entrypoints.json"));
  assert.deepEqual(Object.keys(entrypoints), ["panel", "launcher"]);
  const built = readdirSync(join(folder, "dist"), { recursive: true }).map((name) =>
    `dist/${name}`.replaceAll("\\", "/"),
  );
  for (const { html, files } of Object.values(entrypoints)) {
    assert.ok(files.includes(html));
    assert.ok(files.some((file) => /^dist\/scripts\/[\w-]+-[\w-]{8}\.js$/.test(file)), `${files}`);
    assert.ok(files.some((file) => /^dist\/assets\/[\w-]+-[\w-]{8}\.css$/.test(file)));
    for (const file of files) assert.ok(built.includes(file), file);
    const text = read(folder, html);
    assert.doesNotMatch(text, /<script(?![^>]*src=)|\.ts"|node_modules|https?:/);
    assert.match(text, /src="\.\.\/scripts\//);
  }
  // Building again gives the same files.
  const names = built.sort();
  await buildTheme(folder);
  const again = readdirSync(join(folder, "dist"), { recursive: true });
  assert.deepEqual(again.map((name) => `dist/${name}`.replaceAll("\\", "/")).sort(), names);
});

test("the tokens become custom properties for both schemes", () => {
  const css = tokensToCss(JSON.parse(TOKENS));
  assert.match(css, /^:root\{color-scheme:dark;--glint-background-default:#141518;/);
  assert.match(css, /--glint-panel-height:36px/);
  assert.match(css, /@media \(prefers-color-scheme:light\)\{:root:not\(\[data-glint-scheme\]\)/);
  assert.match(css, /prefers-reduced-motion:reduce\)\{:root\{--glint-motion-duration-fast:0ms/);
});

test("the accent and the text stand in for status colours that a theme leaves out", () => {
  const { colorSchemes, tokens } = JSON.parse(TOKENS);
  const old = Object.entries(colorSchemes.light).filter(([name]) => !name.startsWith("status."));
  const light = { ...Object.fromEntries(old), "status.info.text": "#123456" };
  const css = tokensToCss({ colorSchemes: { light }, tokens });
  assert.ok(css.includes(`--glint-status-danger-fill:${light["accent.default"]};`), css);
  assert.ok(css.includes(`--glint-status-danger-on-fill:${light["text.on-accent"]};`), css);
  assert.equal(css.match(/--glint-status-info-text:/g).length, 1);
  assert.ok(css.includes("--glint-status-info-text:#123456"), css);
});

test("what is outside the browser baseline is named with its place in the source", async () => {
  const folder = theme({
    "src/shared.css": "body {\n  -webkit-backdrop-filter: blur(2px);\n}\n",
  });
  const { warnings } = await buildTheme(folder);
  assert.equal(warnings.length, 1);
  assert.equal(
    warnings[0].message,
    "src/shared.css:2: -webkit-backdrop-filter is outside the browser baseline: WebView2 157 does not support it",
  );
});

for (const [what, files, code] of [
  [
    "a script from the network",
    { "src/shared.ts": 'export { name } from "https://example.com/name.js";' },
    "GLINT_BUILD_REMOTE_IMPORT",
  ],
  [
    "a page that loads from the network",
    { "src/panel/index.html": page("https://example.com/main.js") },
    "GLINT_BUILD_REMOTE_IMPORT",
  ],
  ["a package that is not installed", { "src/shared.ts": 'export { name } from "left-pad";' }],
  ["a surface without a page", { "glint.json": `{${ABOUT} "surfaces":{"dock":{"entry":"src/dock/index.html"}}}` }, "GLINT_BUILD_NO_ENTRY"],
  ["a manifest that is not JSON", { "glint.json": "{" }, "GLINT_BUILD_INVALID_JSON"],
  ["a theme without surfaces", { "glint.json": `{${ABOUT} "surfaces":{}}` }, "GLINT_BUILD_NOTHING_TO_BUILD"],
  ["a manifest the host refuses", { "glint.json": "{}" }, "GLINT_MANIFEST_MISSING_SCHEMA_VERSION"],
  [
    "a surface the host refuses",
    { "glint.json": `{${ABOUT} "surfaces":{"panel":{"entry":"src/panel/index.html","placement":{"kind":"popup"}}}}` },
    "GLINT_SURFACE_UNSUPPORTED_PLACEMENT",
  ],
]) {
  test(`refused: ${what}`, async () => {
    const folder = theme(files);
    await assert.rejects(buildTheme(folder), (error) => {
      if (code) assert.equal(error.code, code, error.message);
      return true;
    });
    assert.equal(existsSync(join(folder, "dist")), false, "nothing half-built is left");
  });
}
