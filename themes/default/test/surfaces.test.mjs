// THM-002 and A11Y-002: the packaged surfaces in a real browser, under the CSP
// a native host sends, against the SDK's in-memory host. What is tested is
// dist/, the files that go into the binary.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createMockHost } from "@glint/sdk/mock";
import { connect, launch, serve } from "@glint/theme-build/browser";

const theme = fileURLToPath(new URL("..", import.meta.url)).replace(/[\\/]$/, "");
const manifest = JSON.parse(readFileSync(`${theme}/glint.json`, "utf8"));
const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

const SIZES = {
  panel: { width: 1280, height: 40 },
  launcher: { width: 560, height: 420 },
  "control-center": { width: 360, height: 460 },
  "custom:official.default.clock": { width: 1280, height: 720 },
};

const everything = {
  "system.audio.read": "supported",
  "system.audio.write": "supported",
  "system.battery.read": "supported",
  "system.network.read": "supported",
  "desktop.workspaces.read": "supported",
  "desktop.workspaces.switch": "supported",
};
const readings = [
  { topic: "audio", percent: 40, muted: false },
  { topic: "battery", percent: 80, charging: true },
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
const host = (options = {}) =>
  createMockHost({
    capabilities: everything,
    readings,
    surfaces: Object.keys(manifest.surfaces),
    ...options,
  });

/** Opens a surface as the manifest declares it. */
async function open(surface, mock = host(), options = {}) {
  const page = await browser.open(`${server.url}/${manifest.surfaces[surface].entry}`, {
    ...SIZES[surface],
    onMessage: connect(mock.bridge),
    ...options,
  });
  await page.until("document.querySelector('#root').childElementCount > 0 || document.fonts.ready");
  return page;
}

const names = (page) =>
  page.evaluate(
    "[...document.querySelectorAll('button')].map((b) => b.ariaLabel ?? b.innerText.trim())",
  );
const focused = (page) =>
  page.evaluate("document.activeElement.ariaLabel ?? document.activeElement.innerText");

test("the panel shows the host's readings and its buttons work", async () => {
  const mock = host({ context: { locale: "en-GB" } });
  const page = await open("panel", mock);
  await page.until("document.querySelector('time') && document.body.innerText.includes('80 %')");
  const text = await page.text();
  for (const shown of ["Glint", "40 %", "80 %"]) assert.ok(text.includes(shown), text);
  assert.match(text, /\b\d\d:\d\d\b/);
  assert.deepEqual(await names(page), [
    "Glint",
    "Workspace 1",
    "Workspace 2",
    "Workspace 3",
    "Workspace 4",
    "Control center",
  ]);
  // Every button is reached with Tab, in the order it is seen, and Enter works.
  const order = [];
  for (let press = 0; press < 6; press++) {
    await page.key("Tab");
    order.push(await focused(page));
  }
  assert.deepEqual(order, await names(page));
  await page.key("Enter", { text: "\r" });
  await page.until("true");
  assert.ok(mock.shown.has("control-center"));
  await page.evaluate("document.querySelectorAll('.workspaces button')[2].click()");
  await page.until("document.querySelector('[aria-current=true]').innerText === '3'");

  // Taking a permission back shows at once.
  mock.setCapability("desktop.workspaces.switch", "permission-required");
  await page.until("document.querySelector('.workspaces button').disabled");
  mock.setCapability("system.audio.read", "permission-required");
  await page.until("!document.body.innerText.includes('40 %')");
  assert.deepEqual(page.problems, []);
  await page.close();
});

test("on a host that offers nothing, every surface still opens and says so", async () => {
  const nothing = () => host({ capabilities: {}, readings: [] });
  const panel = await open("panel", nothing());
  await panel.until("document.querySelector('button')");
  assert.deepEqual(await names(panel), ["Glint", "Control center"]);
  assert.equal(await panel.evaluate("document.querySelector('time')"), null);

  const center = await open("control-center", nothing());
  await center.until("document.body.innerText.includes('offers no volume')");
  assert.equal(await center.evaluate("document.querySelectorAll('input, button').length"), 0);

  const launcher = await open("launcher", nothing());
  await launcher.until("document.querySelectorAll('[role=option]').length === 2");

  // Without a host at all, as in an ordinary browser.
  const alone = await browser.open(`${server.url}/${manifest.surfaces.panel.entry}`, SIZES.panel);
  await alone.until("document.querySelector('button')");
  assert.deepEqual(await names(alone), ["Glint", "Control center"]);
  for (const page of [panel, center, launcher, alone]) {
    assert.deepEqual(page.problems, []);
    await page.close();
  }
});

test("the launcher finds actions, runs them with Enter and closes with Escape", async () => {
  const mock = host();
  const page = await open("launcher", mock);
  await page.until("document.querySelectorAll('[role=option]').length === 6");
  assert.equal(await focused(page), "Search");
  await page.insert("mute");
  await page.until("document.querySelectorAll('[role=option]').length === 1");
  await page.key("Enter", { text: "\r" });
  await page.until("document.querySelector('input').value === ''");
  assert.ok(
    mock.requests.some((r) => r.method === "system.audio.set" && r.params.muted === true),
  );
  assert.equal(mock.requests.at(-1).method, "surfaces.close");

  // Arrow keys move, and go around at the end; the focus stays in the field.
  const selected = () => page.evaluate("document.querySelector('[aria-selected=true]').id");
  await page.key("ArrowDown");
  await page.until("document.querySelector('[aria-selected=true]').id === 'result-1'");
  await page.key("ArrowUp");
  await page.key("ArrowUp");
  await page.until("document.querySelector('[aria-selected=true]').id === 'result-5'");
  assert.equal(
    await page.evaluate("document.activeElement.getAttribute('aria-activedescendant')"),
    await selected(),
  );

  await page.insert("no such thing");
  await page.until("document.body.innerText.includes('Nothing found')");
  await page.key("Escape");
  await page.until("true");
  assert.deepEqual(mock.requests.at(-1).params, { id: "launcher" });
  assert.equal(mock.requests.at(-1).method, "surfaces.close");
  assert.deepEqual(page.problems, []);
  await page.close();
});

test("the control center keeps Tab inside and shows only confirmed values", async () => {
  const mock = host();
  const page = await open("control-center", mock);
  await page.until("document.querySelector('input')");
  const order = [];
  for (let press = 0; press < 7; press++) {
    await page.key("Tab");
    order.push(await focused(page));
  }
  const all = ["Mute", "Volume", "Workspace 1", "Workspace 2", "Workspace 3", "Workspace 4"];
  assert.deepEqual(order, [...all, "Mute"]);
  await page.key("Tab", { shift: true });
  assert.equal(await focused(page), "Workspace 4");

  // The slider works with the arrow keys.
  await page.evaluate("document.querySelector('input').focus()");
  await page.key("ArrowRight");
  await page.until("document.querySelector('output').innerText === '41 %'");

  // A refused change goes back and is explained.
  mock.fail("system.audio.set", { kind: "failure", message: "The device refused." });
  await page.key("ArrowRight");
  await page.until("document.body.innerText.includes('did not change')");
  assert.equal(await page.evaluate("document.querySelector('output').innerText"), "41 %");
  assert.equal(await page.evaluate("document.querySelector('input').value"), "41");
  await page.evaluate("document.querySelector('[aria-label=Mute]').click()");
  await page.until("document.querySelector('[role=status]')");
  assert.equal(
    await page.evaluate("document.querySelector('[aria-label=Mute]').ariaPressed"),
    "false",
  );

  mock.setCapability("system.audio.write", "read-only");
  await page.until("document.querySelector('input').disabled");
  await page.key("Escape");
  await page.until("true");
  assert.equal(mock.requests.at(-1).method, "surfaces.close");
  assert.deepEqual(page.problems, []);
  await page.close();
});

test("the user's tokens and reduced motion reach the page", async () => {
  const page = await open(
    "control-center",
    host({
      tokens: { scheme: "light", values: { "text.primary": "#101010" } },
      context: { reducedMotion: true, locale: "de" },
    }),
  );
  await page.until("document.documentElement.lang === 'de'");
  assert.equal(await page.evaluate("getComputedStyle(document.body).color"), "rgb(16, 16, 16)");
  const moving = "document.getAnimations().filter((a) => a.playState === 'running').length";
  await page.until("document.querySelector('.ring')");
  assert.equal(await page.evaluate(moving), 0);
  await page.close();

  // The system's own setting counts without the host.
  for (const [value, expected] of [
    ["reduce", 0],
    ["no-preference", 1],
  ]) {
    const other = await open("control-center", host(), {
      media: [{ name: "prefers-reduced-motion", value }],
    });
    await other.until("document.querySelector('.ring')");
    assert.equal(await other.evaluate(moving), expected, value);
    await other.close();
  }
});

for (const surface of Object.keys(manifest.surfaces)) {
  test(`a11y: ${surface} passes axe in both color schemes`, async () => {
    for (const scheme of ["dark", "light"]) {
      for (const capabilities of [everything, {}]) {
        const page = await open(surface, host({ capabilities }), {
          media: [{ name: "prefers-color-scheme", value: scheme }],
        });
        await page.until("document.querySelector('#root').childElementCount > 0");
        await page.until("document.readyState === 'complete'");
        // The bridge answers in a moment; wait until the page is quiet.
        await page.evaluate("new Promise((done) => setTimeout(done, 150))");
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
        assert.deepEqual(violations, [], `${scheme} ${Object.keys(capabilities).length}`);
        assert.ok(passes > 5);
        if (process.env.GLINT_PICTURES && capabilities === everything) {
          console.error(`picture ${surface} ${scheme} ${await page.picture()}`);
        }
        await page.close();
      }
    }
  });
}
