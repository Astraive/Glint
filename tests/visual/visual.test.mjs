// QA-008: every surface of the default theme and of the examples, drawn by the
// WebView2, against a picture from before.
//
//   cargo build -p glint-windows --example blank_webview   on Windows, once
//   pnpm run test:visual                                   compares
//   UPDATE_BASELINES=1 pnpm run test:visual                replaces the pictures
//
// CHROME_BIN names the program: target/debug/examples/blank_webview.exe. The
// runtime and the fonts are those of the hosted Windows runner, so CI is the
// judge. A picture that differs, or is new, is printed as text, because CI uploads
// nothing: copy it from the log into `node show.mjs`.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createMockHost } from "@glint/sdk/mock";
import { connect, launch, serve } from "@glint/theme-build/browser";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const THEMES = ["themes/default", "examples/declarative-theme", "examples/react-theme", "examples/widget"];
// An edge spans its monitor and a desktop surface fills it.
const MONITOR = { width: 1280, height: 720 };
const PANEL_HEIGHT = 40;

// The same moment, computer and language each time.
const readings = [
  { topic: "audio", percent: 40, muted: false },
  { topic: "battery", percent: 80, charging: true },
  { topic: "brightness", percent: 70 },
  { topic: "clock", unixSeconds: 1_766_480_400 },
  { topic: "network", online: true },
  { topic: "workspaces", active: 2, count: 4 },
];
// These show nothing until something happens.
const HAPPENS = {
  "default-notification": (mock) => mock.setReading({ topic: "network", online: false }),
  "default-volume-osd": (mock) => levelChanged(mock, "volume"),
  "default-brightness-osd": (mock) => levelChanged(mock, "brightness"),
};
const levelChanged = (mock, level) =>
  mock.bridge.request({
    version: 1,
    requestId: "visual",
    method: "theme.channel.publish",
    params: { channel: "level", value: level },
  });

// Text is not drawn the same to the last shade by two versions of the engine. One
// other digit in a panel is more than this many pixels, whatever the size.
const SHADE = 40;
const PIXELS = 20;

let browser;
before(async () => {
  // On Windows a real WebView2; elsewhere a Chrome, for a look while you work.
  browser = await launch({ onePage: process.platform === "win32" });
  console.log(`engine: ${await browser.version()}`);
});
after(() => browser?.close());

function sizeOf({ placement = {} }, id) {
  if (placement.kind === "desktop") return MONITOR;
  if (placement.kind === "edge" || (placement.kind === undefined && !placement.width)) {
    return { width: MONITOR.width, height: placement.height ?? PANEL_HEIGHT };
  }
  assert.ok(placement.width && placement.height, `${id} has no fixed size`);
  return { width: placement.width, height: placement.height };
}

/** How two pictures differ, seen by the browser that drew them. */
async function compare(page, before, now) {
  return page.evaluate(`(async () => {
    const pixels = async (data) => {
      const image = await createImageBitmap(await (await fetch("data:image/png;base64," + data)).blob());
      const canvas = new OffscreenCanvas(image.width, image.height);
      const context = canvas.getContext("2d");
      context.drawImage(image, 0, 0);
      return context.getImageData(0, 0, image.width, image.height);
    };
    const [a, b] = [await pixels(${JSON.stringify(before)}), await pixels(${JSON.stringify(now)})];
    if (a.width !== b.width || a.height !== b.height) return { differing: Infinity };
    // What differs is white, the rest a shadow of the picture.
    let differing = 0;
    for (let at = 0; at < a.data.length; at += 4) {
      const off = Math.max(...[0, 1, 2, 3].map((channel) => Math.abs(a.data[at + channel] - b.data[at + channel])));
      if (off > ${SHADE}) differing += 1;
      for (let channel = 0; channel < 3; channel++) b.data[at + channel] = off > ${SHADE} ? 255 : b.data[at + channel] / 4;
      b.data[at + 3] = 255;
    }
    const canvas = new OffscreenCanvas(b.width, b.height);
    canvas.getContext("2d").putImageData(b, 0, 0);
    const bytes = new Uint8Array(await (await canvas.convertToBlob()).arrayBuffer());
    return { differing, picture: bytes.toBase64() };
  })()`);
}

const print = (name, data) => console.log(`::group::picture ${name}\nPNG ${name} ${data}\n::endgroup::`);

/** A picture of one surface as its manifest places it. */
async function draw(folder, id, { seen = readings, happens } = {}) {
  const theme = here(`../../${folder}`);
  const manifest = JSON.parse(readFileSync(`${theme}/glint.json`, "utf8"));
  const server = await serve(theme);
  const mock = createMockHost({
    capabilities: Object.fromEntries((manifest.optionalCapabilities ?? []).map((it) => [it, "supported"])),
    readings: seen,
    surfaces: Object.keys(manifest.surfaces),
    context: { locale: "en-GB", reducedMotion: true },
  });
  const surface = manifest.surfaces[id];
  const page = await browser.open(`${server.url}/${surface.entry}`, {
    ...sizeOf(surface, id),
    // Without motion there is one right picture.
    media: [
      { name: "prefers-color-scheme", value: "dark" },
      { name: "prefers-reduced-motion", value: "reduce" },
    ],
    timezone: "UTC",
    onMessage: connect(mock.bridge),
  });
  await page.until("!document.querySelector('#root') || document.querySelector('#root').childElementCount > 0");
  await page.evaluate("document.fonts.ready.then(() => new Promise((done) => setTimeout(done, 500)))");
  if (happens) {
    happens(mock);
    await new Promise((done) => setTimeout(done, 300));
  }
  const started = performance.now();
  const picture = await page.screenshot();
  console.log(`${folder} ${id}: ${Math.round(performance.now() - started)} ms to draw`);
  await page.close();
  await server.close();
  return picture;
}

async function difference(before, now) {
  const blank = await browser.open("data:text/html,", MONITOR);
  const found = await compare(blank, before, now);
  await blank.close();
  return found;
}

const expected = new Set();
for (const folder of THEMES) {
  const manifest = JSON.parse(readFileSync(here(`../../${folder}/glint.json`), "utf8"));
  for (const id of Object.keys(manifest.surfaces)) {
    const name = `${basename(folder)}-${id.split(".").at(-1).replace("custom:", "")}`;
    expected.add(`${name}.png`);
    test(name, async () => {
      const now = await draw(folder, id, { happens: HAPPENS[name] });
      const file = here(`baselines/${name}.png`);
      if (process.env.UPDATE_BASELINES) {
        writeFileSync(file, now, "base64");
        return;
      }
      if (!existsSync(file)) {
        print(name, now);
        assert.fail(`${name} has no baseline`);
      }
      const { differing, picture } = await difference(readFileSync(file, "base64"), now);
      console.log(`${name}: ${differing} pixels differ`);
      if (differing > PIXELS) {
        print(name, now);
        if (picture) print(`${name}-difference`, picture);
        assert.fail(`${name} looks different: ${differing} pixels`);
      }
    });
  }
}

test("one minute later is a difference, and the same minute is none", async () => {
  const seen = readings.map((it) => (it.topic === "clock" ? { ...it, unixSeconds: it.unixSeconds + 60 } : it));
  for (const clock of [
    ["examples/widget", "custom:example.mercury.clock"],
    ["themes/default", "panel"],
  ]) {
    const now = await draw(...clock);
    assert.ok((await difference(now, await draw(...clock))).differing <= PIXELS);
    const { differing, picture } = await difference(now, await draw(...clock, { seen }));
    console.log(`${clock.join(" ")}: ${differing} pixels in another minute`);
    assert.ok(differing > PIXELS, `${differing}`);
    assert.ok(picture.length > 0);
  }
});

test("every baseline is of a surface that exists", () => {
  assert.deepEqual(readdirSync(here("baselines")).filter((file) => file.endsWith(".png") && !expected.has(file)), []);
});
