// SDK-007: a feature outside the baseline is named with its engine, and the
// published table says exactly what the data says.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { BASELINE, lintBaseline } from "../src/baseline.mjs";

const css = (text: string) => lintBaseline(text, { file: "panel.css", language: "css" });
const js = (text: string) => lintBaseline(text, { file: "panel.js", language: "js" });

test("an unsupported feature is a warning that names the engine and the place", () => {
  const [prefix, ...rest] = css(".panel {\n  color: red;\n  -webkit-backdrop-filter: blur(8px);\n}\n");
  assert.equal(rest.length, 0);
  assert.ok(prefix);
  assert.deepEqual(prefix.engines, ["WebView2 157"]);
  assert.equal(
    prefix.message,
    "panel.css:3: -webkit-backdrop-filter is outside the browser baseline: WebView2 157 does not support it",
  );
  const [memory] = js("const x = 1;\nperformance.measureUserAgentSpecificMemory();");
  assert.ok(memory);
  assert.deepEqual([memory.line, memory.engines], [2, ["WebView2 157"]]);
});

test("a Chromium-only feature names the WebKit engines", () => {
  const [region] = css(".panel{-webkit-app-region:drag}");
  assert.ok(region);
  assert.deepEqual(region.engines, ["WebKitGTK", "WKWebView"]);
  assert.match(region.message, /WebKitGTK and WKWebView do not have it/);
});

test("what nobody measured names all three engines", () => {
  for (const [text, feature] of [
    [".a { width: if(style(--x: 1): 1px); }", "if()"],
    ["@function --double(--x) { result: calc(var(--x) * 2); }", "@function"],
    ["@nobody-knows { a { color: red } }", "@nobody-knows"],
    ["dialog:open { color: red }", ":open"],
  ] as const) {
    const [warning, ...rest] = css(text);
    assert.ok(warning, text);
    assert.equal(rest.length, 0, text);
    assert.equal(warning.feature, feature);
    assert.deepEqual(warning.engines, ["WebView2 157", "WebKitGTK", "WKWebView"]);
  }
  assert.equal(js("const now = Temporal.Now.instant()")[0]?.feature, "Temporal");
});

test("the baseline itself, comments, strings and look-alikes are silent", () => {
  assert.deepEqual(
    css(`@charset "utf-8";
@layer base { .a:has(.b) { backdrop-filter: blur(4px); color: color-mix(in oklch, red, blue); } }
@media (prefers-reduced-motion: reduce) { .a { animation: none } }
/* -webkit-backdrop-filter: none; @function */
.b::after { content: "zoom: 1; @function"; --zoom: 1; transform: scale(1); }
.c { background: url(zoom:1.png); }`),
    [],
  );
  assert.deepEqual(
    js(`// Temporal
const text = "Temporal"; const a = { Temporal: 1 }.b; my.Temporal; TemporalLobe();
element.animate([], 100); /* navigator.getBattery() */`),
    [],
  );
});

test("the WebKit engines stay unverified until they are measured", () => {
  const { webview2, webkitgtk, wkwebview } = BASELINE.engines;
  assert.deepEqual(
    [webview2.status, webkitgtk.status, wkwebview.status],
    ["measured", "unverified", "unverified"],
  );
});

test("the published table matches the data", () => {
  const words: Record<string, string> = {
    supported: "yes",
    unsupported: "**no**",
    "not-measured": "not measured",
  };
  const rows = BASELINE.features.map(({ id, language, webview2, portable, note }) => {
    const webkit = portable === false ? "**no**" : "unverified";
    return `| \`${id}\` | ${language.toUpperCase()} | ${words[webview2]} | ${webkit} | ${webkit} | ${note ?? ""} |`;
  });
  const doc = readFileSync(
    new URL("../../../docs/spec/browser-baseline.md", import.meta.url),
    "utf8",
  );
  const table = doc.split("\n").filter((line) => /^\| `.*\| (CSS|JS) \|/.test(line));
  assert.deepEqual(table, rows);
});
