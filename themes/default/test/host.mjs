// What the tests of the surfaces share: the packaged pages of dist/ in a real
// browser, under the CSP a native host sends, against the SDK's in-memory host.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { after, before } from "node:test";
import { fileURLToPath } from "node:url";
import { createMockHost } from "@glint/sdk/mock";
import { connect, launch, serve } from "@glint/theme-build/browser";

const theme = fileURLToPath(new URL("..", import.meta.url)).replace(/[\\/]$/, "");
export const manifest = JSON.parse(readFileSync(`${theme}/glint.json`, "utf8"));
const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

const SIZES = {
  panel: { width: 1280, height: 40 },
  "custom:official.default.clock": { width: 1280, height: 720 },
};

/** Everything the theme can use, offered and allowed. */
export const everything = Object.fromEntries(
  manifest.optionalCapabilities.map((id) => [id, "supported"]),
);
export const readings = [
  { topic: "audio", percent: 40, muted: false },
  { topic: "battery", percent: 80, charging: true },
  { topic: "brightness", percent: 60 },
  // 23 December 2025, 09:00 UTC.
  { topic: "clock", unixSeconds: 1_766_480_400 },
  { topic: "network", online: true },
  { topic: "workspaces", active: 2, count: 4 },
];

let browser;
let server;
before(async () => {
  browser = await launch();
  server = await serve(theme);
});
after(async () => {
  await browser?.close();
  await server?.close();
});

/** A host with everything, or with `options`. */
export const host = (options = {}) =>
  createMockHost({
    capabilities: everything,
    readings,
    surfaces: Object.keys(manifest.surfaces),
    ...options,
  });

/** Opens a surface as the manifest declares it; `null` for no host at all. */
export async function open(surface, mock = host(), options = {}) {
  const { entry, placement } = manifest.surfaces[surface];
  const page = await browser.open(`${server.url}/${entry}`, {
    ...(SIZES[surface] ?? { width: placement.width, height: placement.height }),
    ...(mock && { onMessage: connect(mock.bridge) }),
    ...options,
  });
  // A surface that has nothing to show stays empty, but it asked for its tokens.
  await page.until(
    "document.querySelector('#root').childElementCount > 0 || document.documentElement.dataset.glintScheme",
  );
  return page;
}

/** Lets the bridge answer, and timers of the page run. */
export const settle = (page, ms = 150) =>
  page.evaluate(`new Promise((done) => setTimeout(done, ${ms}))`);

/** Waits until the surface asked to be shown: it does so just after it has drawn itself. */
export async function shows(mock, id) {
  for (let left = 250; left > 0 && !mock.shown.has(id); left--)
    await new Promise((done) => setTimeout(done, 20));
  assert.ok(mock.shown.has(id), `${id} is shown`);
}

export const names = (page) =>
  page.evaluate(
    "[...document.querySelectorAll('button')].map((b) => b.ariaLabel ?? b.innerText.trim().split('\\n')[0])",
  );
export const focused = (page) =>
  page.evaluate(
    "document.activeElement.ariaLabel ?? document.activeElement.innerText.trim().split('\\n')[0]",
  );

/** Fails for everything axe-core finds. Returns how many rules passed. */
export async function audit(page, what) {
  await page.evaluate(axe);
  const { violations, passes } = await page.evaluate(
    `axe.run(document, { resultTypes: ['violations'], rules: {
       // One landmark is enough for a surface; it is not a web page.
       'page-has-heading-one': { enabled: false },
     } }).then(({ violations, passes }) => ({
       violations: violations.map(({ id, nodes }) => id + ': ' + nodes[0].html),
       passes: passes.length,
     }))`,
  );
  assert.deepEqual(violations, [], what);
  return passes;
}
