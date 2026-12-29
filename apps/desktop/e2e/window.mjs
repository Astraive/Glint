// The manager in its real window (WebView2) against a real core, on Windows:
// review, install, pin, use and remove a theme; an invalid file; files that
// are opened with the manager, chosen in it and dropped on it; the navigation
// and command guard (MGR-002, MGR-004, MGR-012); the welcome, Integrations,
// Settings and Customize pages against what the CLI says (MGR-009, MGR-011,
// PRF-004); the profile editor (MGR-007, MGR-008); Discover without a network
// (MGR-005), with a registry that lies (MGR-013) and an address that does not
// answer (MGR-006); the Preview page and the window it shows themes in (MGR-003); and
// that every page fits, reads, is worked with the keyboard alone and moves as it
// should (A11Y-001).
//
//   node apps/desktop/e2e/window.mjs <folder with glint, glint-daemon and glint-desktop>
//
// It drives the page over the WebView2 debugging port, which only a debug
// build opens, and needs only axe-core installed. Everything lives in a temporary folder except one export, which
// goes to the downloads folder like a user's and is deleted again. Pictures
// are described in the log (a coarse drawing and numbers), not stored.

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { hostname, tmpdir, userInfo } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { crc32, deflateSync, inflateSync } from "node:zlib";

const bin = resolve(process.argv[2] ?? "target/debug");
const work = mkdtempSync(join(tmpdir(), "glint-window-"));
const PORT = 9333;
const ID = "dev.example.midnight";

// A theme whose reason texts, publisher and platforms the review must show.
function themeFolder(version) {
  const folder = join(work, `midnight-${version}`);
  mkdirSync(join(folder, "panel"), { recursive: true });
  writeFileSync(join(folder, "panel/index.html"), "<!doctype html><html><head></head><body>panel</body></html>");
  writeFileSync(
    join(folder, "glint.json"),
    JSON.stringify({
      schemaVersion: 1,
      kind: "theme",
      id: ID,
      name: "Midnight",
      description: "A quiet dark panel.",
      version,
      author: { name: "Fixture Author" },
      license: "MIT",
      compatibility: { glint: ">=0.0.0", platforms: ["windows"] },
      renderer: { kind: "glint-web", entrypointVersion: 1 },
      requiredCapabilities: [],
      optionalCapabilities: ["surface.panel", "system.audio.write"],
      surfaces: { panel: { entry: "panel/index.html" } },
    }),
  );
  return folder;
}

function glint(home, ...args) {
  const run = spawnSync(join(bin, "glint"), [...args, "--json"], {
    cwd: work,
    env: { ...process.env, GLINT_HOME: home },
    encoding: "utf8",
  });
  const envelope = JSON.parse(run.stdout);
  assert.equal(run.status, 0, `glint ${args.join(" ")}: ${run.stdout}`);
  return envelope.data;
}

/** The theme as a `.glint` file, packed by the CLI in a home of its own. */
function archive(version) {
  const home = join(work, `pack-${version}`);
  const file = join(work, `midnight-${version}.glint`);
  glint(home, "theme", "import", themeFolder(version));
  glint(home, "theme", "export", "-o", file, ID);
  return file;
}

/** A black PNG, whose header may say another size than it has. */
function picture(width, height, rows = height) {
  const chunk = (kind, data) => {
    const body = Buffer.concat([Buffer.from(kind), data]);
    const [size, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
    size.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc32(body));
    return Buffer.concat([size, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 0, 0, 0, 0], 8);
  const pixels = deflateSync(Buffer.alloc(rows * (Math.min(width, 64) + 1)));
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", header), chunk("IDAT", pixels), chunk("IEND", Buffer.alloc(0))]);
}

/** What Windows itself says about its taskbar and its screens. */
function desktop() {
  const script = `
Add-Type -AssemblyName System.Windows.Forms
Add-Type 'using System; using System.Runtime.InteropServices; public static class Bar {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string kind, string title);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window); }'
$bar = [Bar]::FindWindow('Shell_TrayWnd', $null)
$area = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
@{ taskbar = ($bar -ne [IntPtr]::Zero) -and [Bar]::IsWindowVisible($bar); screens = [System.Windows.Forms.Screen]::AllScreens.Count; area = "$area" } | ConvertTo-Json`;
  const run = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  return JSON.parse(run.stdout);
}

/** Where Windows has the manager's page and the preview's window, and a picture of the screen. */
function windows(title) {
  const file = join(work, "screen.png");
  const script = `
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public static class Find {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string kind, string title);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint which);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point); }'
$main = [Find]::FindWindow([NullString]::Value, 'Glint')
$preview = [Find]::FindWindow([NullString]::Value, 'Glint preview')
$at = New-Object Find+Point; [void][Find]::ClientToScreen($main, [ref]$at)
$rect = New-Object Find+Rect; [void][Find]::GetWindowRect($preview, [ref]$rect)
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$image = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
[System.Drawing.Graphics]::FromImage($image).CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$image.Save('${file}')
$front = [Find]::GetForegroundWindow()
@{ page = @($at.X, $at.Y); place = @($rect.Left, $rect.Top, $rect.Right, $rect.Bottom); there = $preview -ne [IntPtr]::Zero
   owned = [Find]::GetWindow($preview, 4) -eq $main; front = $(if ($front -eq $preview) { 'preview' } elseif ($front -eq $main) { 'manager' } else { 'other' }) } | ConvertTo-Json`;
  const run = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  if (title) draw(decodePng(readFileSync(file)), title);
  return JSON.parse(run.stdout);
}

/** A window of another application that puts itself in front, as if somebody works in it. */
const OTHER_APPLICATION = `
Add-Type -AssemblyName System.Windows.Forms
Add-Type 'using System; using System.Runtime.InteropServices; public static class Front {
  [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window); }'
$form = New-Object System.Windows.Forms.Form
$form.Text = 'Another application'
$form.Add_Shown({
  # Windows lets a process take the front only after a key press of its own.
  [Front]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
  [Front]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
  [void][Front]::SetForegroundWindow($form.Handle)
})
[System.Windows.Forms.Application]::Run($form)`;

const step = (text) => console.log(`\n== ${text}`);

/** Try until it holds. */
async function until(what, check, ms = 20_000) {
  const end = Date.now() + ms;
  for (;;) {
    let last;
    try {
      const value = await check();
      if (value) return value;
    } catch (error) {
      last = error;
    }
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`, { cause: last });
    await sleep(100);
  }
}

/** The page over the Chrome DevTools protocol. */
class Page {
  #socket;
  #next = 0;
  #waiting = new Map();
  console = [];

  /** The first target on `port` that `is` finds: a window's page, or a frame of another origin. */
  static async open(port = PORT, is = (entry) => entry.type === "page") {
    const target = await until("the page to look into", async () => {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      return targets.find(is);
    }, 60_000);
    const page = new Page();
    page.#socket = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((done, failed) => {
      page.#socket.onopen = done;
      page.#socket.onerror = failed;
    });
    page.#socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message.method === "Runtime.consoleAPICalled") {
        page.console.push(message.params.args.map((arg) => arg.value).join(" "));
      }
      const waiting = page.#waiting.get(message.id);
      if (!waiting) return;
      page.#waiting.delete(message.id);
      if (message.error) waiting.failed(new Error(message.error.message));
      else waiting.done(message.result);
    };
    await page.send("Runtime.enable");
    await page.send("DOM.enable");
    return page;
  }

  send(method, params = {}) {
    this.#next += 1;
    const id = this.#next;
    return new Promise((done, failed) => {
      this.#waiting.set(id, { done, failed });
      this.#socket.send(JSON.stringify({ id, method, params }));
    });
  }

  async run(expression) {
    const { result, exceptionDetails } = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (exceptionDetails) throw new Error(`${expression}: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`);
    return result.value;
  }

  text = (selector) => this.run(`document.querySelector(${JSON.stringify(selector)})?.innerText ?? ""`);

  async key(key, code, text) {
    const event = { key, code: key === " " ? "Space" : key, windowsVirtualKeyCode: code };
    await this.send("Input.dispatchKeyEvent", { type: "keyDown", ...event, ...(text ? { text } : {}) });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
  }

  tab = () => this.key("Tab", 9);
  enter = () => this.key("Enter", 13, "\r");
  space = () => this.key(" ", 32, " ");
  escape = () => this.key("Escape", 27);

  /** Tab to the control with this name, like someone without a mouse. */
  async tabTo(name) {
    for (let presses = 0; presses < 80; presses += 1) {
      await this.tab();
      const at = await this.run(`(() => { const e = document.activeElement; return e.getAttribute("aria-label") ?? (e.labels?.[0] ?? e).innerText.trim(); })()`);
      if (at === name) {
        const ring = await this.run(`(() => { const s = getComputedStyle(document.activeElement); return s.outlineStyle !== "none" && parseFloat(s.outlineWidth) >= 2; })()`);
        assert.ok(ring, `${name} shows its focus`);
        return;
      }
    }
    throw new Error(`the Tab key never reached ${name}`);
  }

  async choose(file) {
    const { root } = await this.send("DOM.getDocument");
    const { nodeId } = await this.send("DOM.querySelector", { nodeId: root.nodeId, selector: 'input[type="file"]' });
    await this.send("DOM.setFileInputFiles", { files: [file], nodeId });
  }

  dialog = () => this.run(`document.querySelector(".dialog:not([data-closed])")?.innerText ?? ""`);
  waitDialog = (title) => until(`the question "${title}"`, async () => (await this.dialog()).startsWith(title));
  waitNoDialog = () => until("the dialog to close", () => this.run(`document.querySelector(".dialog") === null`));
  waitNotice = (text) => until(`the notice "${text}"`, async () => (await this.text(".notice")).includes(text));

  /** Show a section by its name in the sidebar. */
  async open(section) {
    await this.run(`[...document.querySelectorAll(".nav-item")].find((e) => e.innerText.trim() === ${JSON.stringify(section)}).click()`);
    await until(`the page ${section}`, () => this.run(`document.querySelector('.nav-item[aria-selected="true"]').innerText.trim() === ${JSON.stringify(section)}`));
  }

  /** Press the button with this name in the open question, or else on the page, once it is there and on. */
  press = (name) =>
    until(`the button "${name}"`, () => this.run(`(() => {
      const place = document.querySelector(".dialog:not([data-closed])") ?? document.querySelector(".page:not([hidden])");
      const button = [...place.querySelectorAll("button:enabled")].find((e) => (e.getAttribute("aria-label") ?? e.innerText.trim()) === ${JSON.stringify(name)});
      button?.click();
      return button !== undefined;
    })()`));

  waitFocus = (text) => until(`the focus on "${text}"`, () => this.run(`document.activeElement.innerText.trim() === ${JSON.stringify(text)}`));

  words = () => this.text(".page:not([hidden])");
  waitWords = (text) => until(`"${text}" on the page`, async () => (await this.words()).includes(text));

  async picture() {
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    return decodePng(Buffer.from(data, "base64"));
  }
}

/** An 8-bit PNG without interlacing, which is what browsers write. */
function decodePng(file) {
  const parts = [];
  let width = 0;
  let height = 0;
  let channels = 4;
  for (let at = 8; at < file.length; ) {
    const length = file.readUInt32BE(at);
    const type = file.toString("latin1", at + 4, at + 8);
    const body = file.subarray(at + 8, at + 8 + length);
    if (type === "IHDR") {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      channels = body[9] === 6 ? 4 : 3;
    }
    if (type === "IDAT") parts.push(body);
    at += length + 12;
  }
  const raw = inflateSync(Buffer.concat(parts));
  const stride = width * channels;
  const pixels = new Uint8Array(stride * height);
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x += 1) {
      const left = x >= channels ? pixels[y * stride + x - channels] : 0;
      const up = y > 0 ? pixels[(y - 1) * stride + x] : 0;
      const corner = x >= channels && y > 0 ? pixels[(y - 1) * stride + x - channels] : 0;
      const guess = left + up - corner;
      const [a, b, c] = [Math.abs(guess - left), Math.abs(guess - up), Math.abs(guess - corner)];
      const paeth = a <= b && a <= c ? left : b <= c ? up : corner;
      const add = [0, left, up, (left + up) >> 1, paeth][filter];
      pixels[y * stride + x] = raw[y * (stride + 1) + 1 + x] + add;
    }
  }
  return {
    width,
    height,
    /** Red, green and blue at a place given as fractions. */
    at(fx, fy) {
      const i = Math.min(height - 1, Math.floor(fy * height)) * stride + Math.min(width - 1, Math.floor(fx * width)) * channels;
      return [pixels[i], pixels[i + 1], pixels[i + 2]];
    },
  };
}

const light = ([r, g, b]) => (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;

/** Log a picture as characters, dark to bright. */
function draw(picture, title) {
  console.log(`-- ${title} (${picture.width} x ${picture.height})`);
  const [columns, rows] = [120, 34];
  for (let y = 0; y < rows; y += 1) {
    let line = "";
    for (let x = 0; x < columns; x += 1) {
      let sum = 0;
      for (let i = 0; i < 16; i += 1) sum += light(picture.at((x + ((i % 4) + 0.5) / 4) / columns, (y + (Math.floor(i / 4) + 0.5) / 4) / rows));
      line += " .:-=+*#%@"[Math.min(9, Math.floor((sum / 16) * 10))];
    }
    console.log(`|${line}|`);
  }
}

/** The part of the window right of the words and below the button, where only the backdrop is. */
function* backdropPixels(picture) {
  for (let y = 0.12; y < 0.85; y += 0.01) for (let x = 0.68; x < 0.96; x += 0.005) yield picture.at(x, y);
}

function assertMonochrome(picture) {
  for (const [r, g, b] of backdropPixels(picture)) {
    assert.ok(!(g > r + 14 && g > b + 14), `a green pixel in the backdrop: ${r},${g},${b}`);
  }
}

function difference(before, after) {
  let changed = 0;
  let all = 0;
  const other = backdropPixels(after);
  for (const pixel of backdropPixels(before)) {
    all += 1;
    if (Math.abs(light(pixel) - light(other.next().value)) > 0.04) changed += 1;
  }
  return changed / all;
}

const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

/** What a person can press, type in or open here: all of it, or only what a question asks. */
const CONTROLS = `(() => {
  const place = document.querySelector(".dialog:not([data-closed])") ?? document;
  return [...place.querySelectorAll("button, input, select, textarea, summary, a[href], [tabindex='0']")]
    .filter((e) => e.checkVisibility({ visibilityProperty: true }) && !e.matches(":disabled, [aria-disabled='true'], [type=file], [aria-hidden='true'], [aria-hidden='true'] *") && !e.closest("[inert]"));
})()`;
const NAME = `(e) => e.getAttribute("aria-label") ?? (e.labels?.[0] ?? e).innerText.trim().split("\\n")[0]`;

/**
 * The page or question that is open now, for somebody without a mouse or without
 * sight (A11Y-001): axe-core finds nothing in either scheme, Tab reaches every
 * control and shows where it is, and nothing moves once motion is off.
 */
async function accessible(page, title) {
  try {
    await audit(page, title);
  } catch (error) {
    if (!(error instanceof assert.AssertionError)) throw error;
    // The other pages are looked at all the same, and the run fails at its end.
    console.log(`${title}: ${error.message}`);
    mistakes.push(title);
    await page.send("Emulation.setEmulatedMedia", { features: [] });
  }
}

const mistakes = [];

async function audit(page, title) {
  await page.run(axe);
  for (const scheme of ["dark", "light"]) {
    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }, { name: "prefers-reduced-motion", value: "reduce" }] });
    await until("what moves to stand still", () => page.run(`document.getAnimations().every((it) => it.playState !== "running")`), 3000);
    const { violations, passes } = await page.run(`axe.run(document, { resultTypes: ["violations"] }).then(({ violations, passes }) => ({
      violations: violations.map(({ id, nodes }) => id + ": " + nodes.map(({ html, failureSummary }) => html.slice(0, 200) + " " + failureSummary).join(" | ")),
      passes: passes.length,
    }))`);
    assert.deepEqual(violations, [], `axe-core on ${title}, ${scheme}`);
    assert.ok(passes > 10, `${passes} rules looked at ${title}`);
  }

  // Tabs and segments are one stop each, moved in with the arrow keys.
  const wanted = await page.run(`(() => {
    const controls = ${CONTROLS};
    controls.forEach((e, index) => { e.dataset.stop = index; });
    const roving = (e) => e.closest("[role=tablist], [role=radiogroup]");
    return controls.filter((e) => !(roving(e) && e.tabIndex < 0)).map((e) => [e.dataset.stop, (${NAME})(e)]);
  })()`);
  const left = new Map(wanted);
  const question = (await page.dialog()) !== "";
  const strayed = [];
  for (let presses = 0; presses < 2 * wanted.length + 10 && left.size > 0; presses += 1) {
    await page.tab();
    const at = await page.run(`(() => {
      const e = document.activeElement;
      if (e === null || e === document.body) return null;
      const { outlineStyle, outlineWidth } = getComputedStyle(e);
      const { top, bottom, left, right } = e.getBoundingClientRect();
      return {
        stop: e.dataset.stop,
        name: (${NAME})(e),
        ring: outlineStyle !== "none" && parseFloat(outlineWidth) >= 2,
        seen: bottom > 0 && right > 0 && top < innerHeight && left < innerWidth,
        inside: document.querySelector(".dialog:not([data-closed])")?.contains(e) ?? null,
      };
    })()`);
    if (at === null) continue;
    if (question && at.inside === false) strayed.push(at.name);
    if (at.stop === undefined || !left.has(at.stop)) continue;
    assert.ok(at.ring, `${at.name} shows its focus on ${title}`);
    assert.ok(at.seen, `${at.name} is in view with the focus on ${title}`);
    left.delete(at.stop);
  }
  assert.deepEqual([...left.values()], [], `the Tab key reaches every control on ${title}`);
  assert.deepEqual(strayed, [], `the Tab key stays in the question on ${title}`);
  await page.run(`document.querySelectorAll("[data-stop]").forEach((e) => delete e.dataset.stop)`);
  await page.send("Emulation.setEmulatedMedia", { features: [] });
  console.log(`${title}: axe-core finds nothing in both schemes, ${wanted.length} stops of the Tab key`);
}

/** Nothing is cut off at any size, every control has a name, and only silver and graphite are behind it. */
async function fits(page, title, mode) {
  const { nodes } = await page.send("Accessibility.getFullAXTree");
  const controls = nodes.filter((node) => !node.ignored && ["button", "tab", "radio", "dialog"].includes(node.role?.value));
  // The sidebar has eight sections and three schemes.
  assert.ok(controls.length > 11, `${controls.length} controls on ${title}`);
  for (const node of controls) assert.ok(node.name?.value, `a ${node.role.value} without a name on ${title}`);
  for (const [width, height] of [[720, 480], [1100, 720], [1920, 1080]]) {
    await page.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await sleep(400);
    // Buttons clip the glint that runs across them; one pixel is text for screen readers;
    // a surface on the small monitor of the layout editor is named in the list below it.
    const wide = await page.run(`[...document.querySelectorAll(".page:not([hidden]), .page:not([hidden]) *")].filter((e) => e.clientWidth > 1 && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== "visible" && !e.matches(".button, .monitor *")).map((e) => e.tagName + "." + e.className)`);
    assert.deepEqual(wide, [], `nothing is cut off at ${width} x ${height} on ${title}`);
    const outside = await page.run(`[...document.querySelectorAll(".page:not([hidden]) :is(h1, h2, h3, p, button, dt, dd, li, summary, code)")].filter((e) => { const b = e.getBoundingClientRect(); return b.width > 1 && (b.right > innerWidth || b.left < 0); }).map((e) => e.innerText)`);
    assert.deepEqual(outside, [], `nothing hangs out at ${width} x ${height} on ${title}`);
    const picture = await page.picture();
    draw(picture, `${title}, ${width} x ${height}`);
    if (mode === "drawn" && width === 1920) assertMonochrome(picture);
  }
  await page.send("Emulation.clearDeviceMetricsOverride");
  await accessible(page, title);
}

const processes = [];
function start(name, args, options = {}) {
  const child = spawn(join(bin, name), args, { cwd: work, stdio: ["pipe", "pipe", "pipe"], ...options });
  child.log = "";
  for (const stream of [child.stdout, child.stderr]) {
    stream.on("data", (data) => {
      child.log += data;
    });
  }
  processes.push(child);
  return child;
}

async function main() {
  step("pack the synthetic themes and start a core");
  const first = archive("1.0.0");
  const second = archive("2.0.0");
  const broken = join(work, "broken.glint");
  writeFileSync(broken, "this is not a package");
  const home = join(work, "home");
  const temporary = join(work, "temporary");
  mkdirSync(temporary);
  const env = {
    ...process.env,
    TEMP: temporary,
    TMP: temporary,
    GLINT_HOME: home,
    // This is about the manager; apps/daemon/e2e shows the surfaces.
    GLINT_SURFACES: "off",
    GLINT_DESKTOP_DEBUG_PORT: String(PORT),
  };
  // Nothing answers at this proxy: the registries are offline, with the list of
  // two days ago.
  env.HTTPS_PROXY = "http://127.0.0.1:9";
  const listed = (id, name, platforms) => ({
    id,
    kind: "theme",
    name,
    version: "1.0.0",
    path: `themes/${id}.glint`,
    preview: `previews/${id}.png`,
    platforms,
    integrity: `sha256:${"0".repeat(64)}`,
  });
  const cache = join(home, "cache", "registries", "official");
  mkdirSync(join(cache, "previews"), { recursive: true });
  // Two pictures were fetched before: a real one, and one that would unpack to
  // 50,000 x 50,000 pixels.
  const library = "https://raw.githubusercontent.com/Astraive/glint-library/main";
  for (const [id, content] of [
    ["official.mono", picture(48, 32)],
    ["official.trap", picture(50_000, 50_000, 1)],
  ]) {
    const key = createHash("sha256").update(`sha256:${"0".repeat(64)} ${library}/previews/${id}.png`).digest("hex");
    writeFileSync(join(cache, "previews", `${key}.png`), content);
  }
  writeFileSync(
    join(cache, "index.json"),
    JSON.stringify({
      cacheVersion: 1,
      url: `${library}/registry.json`,
      etag: null,
      syncedAt: Math.floor(Date.now() / 1000) - 2 * 86_400,
      index: JSON.stringify({
        schemaVersion: 1,
        registryId: "official",
        name: "Fixture library",
        packages: [
          listed("official.mono", "Mono", ["windows"]),
          listed("official.carbon", "Carbon", ["linux"]),
          listed("official.trap", '<img src=x onerror="window.trapped=1">Trap', ["windows"]),
        ],
      }),
    }),
  );
  const core = start("glint-daemon", [], { env });
  await until("the core", () => core.log.includes("ipc listening"));
  assert.equal(glint(home, "theme", "list").route, "daemon");
  const installed = () => glint(home, "theme", "list").packages.map((entry) => `${entry.id}@${entry.version}`);

  step("a file opened with the manager is reviewed first");
  const manager = start("glint-desktop", [first], { env });
  const page = await Page.open();
  await page.waitDialog("Install Midnight?");
  const review = await page.dialog();
  console.log(review);
  for (const text of [
    "Fixture Author, as the package says. Not verified.",
    "Unsigned. Nobody has checked who made this theme",
    "Local file midnight-1.0.0.glint",
    "Windows",
    "surface.panel",
    "Show the panel surface",
    "system.audio.write",
    "How to revoke",
  ]) {
    assert.ok(review.includes(text), `the review says "${text}"`);
  }
  assert.ok(await page.run(`document.querySelector(".dialog").contains(document.activeElement)`), "focus is in the dialog");
  assert.deepEqual(installed(), []);
  draw(await page.picture(), "review");
  await accessible(page, "the review of a file");
  await page.escape();
  await page.waitNoDialog();
  assert.equal(await page.text(".headline"), "Nothing installed");
  assert.deepEqual(installed(), [], "Escape installs nothing");

  step("a chosen file is installed with the keyboard alone");
  await page.choose(first);
  await page.waitDialog("Install Midnight?");
  await page.tabTo("Install");
  await page.enter();
  await page.waitNotice("Midnight 1.0.0 is installed.");
  await page.waitNoDialog();
  assert.deepEqual(installed(), [`${ID}@1.0.0`]);
  assert.match(await page.text(".themes"), /dev\.example\.midnight\s+1\.0\.0, Local file midnight-1\.0\.0\.glint, .*Not in use/s);
  draw(await page.picture(), "installed");

  step("an invalid file says why and changes nothing");
  await page.choose(broken);
  await page.waitNotice("broken.glint was not installed. Nothing changed.");
  await page.waitNotice("Nothing of the file was kept.");
  console.log(await page.text(".notice"));
  assert.match(await page.text(".notice"), /GLINT_PACKAGE_/);
  assert.equal(await page.dialog(), "");
  assert.deepEqual(installed(), [`${ID}@1.0.0`]);

  step("a file dropped on the window");
  // Without motion the picture only changes when it has to.
  await page.run(`document.querySelector(".motion-switch").click()`);
  await sleep(500);
  // A machine without a GPU takes its time to compile the shader.
  const mode = await until("the backdrop", async () => {
    const now = await page.run(`document.querySelector(".backdrop").dataset.mode`);
    return now !== "loading" && now;
  }, 120_000);
  await sleep(1000);
  const settled = await page.picture();
  const dropping = spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(import.meta.dirname, "drop.ps1"), "-ProcessId", String(manager.pid), "-File", second], { stdio: "inherit" });
  const dropped = new Promise((done) => dropping.on("exit", done));
  await until("the window to notice the file", async () => (await page.text(".lead")).startsWith("Drop the file"));
  const lifted = await page.picture();
  draw(lifted, "a file over the window");
  console.log(`backdrop: ${mode}`);
  if (mode === "drawn") {
    assertMonochrome(settled);
    const changed = difference(settled, lifted);
    console.log(`the stack lifts: ${(changed * 100).toFixed(1)}% of the backdrop changed`);
    assert.ok(changed > 0.03, "the stack lifts apart for a file");
  }
  await dropped;
  await page.waitDialog("Install Midnight?");
  assert.ok((await page.dialog()).includes("Local file midnight-2.0.0.glint"));
  await page.run(`document.querySelector(".dialog .metal").click()`);
  await page.waitNotice("Midnight 2.0.0 is installed.");
  await page.waitNoDialog();
  assert.deepEqual(installed(), [`${ID}@1.0.0`, `${ID}@2.0.0`]);
  if (mode === "drawn") {
    await sleep(300);
    assert.ok(difference(settled, await page.picture()) < 0.01, "the stack settles again");
  }

  step("a pinned theme cannot be removed");
  await page.tabTo(`Pin ${ID} 1.0.0`);
  await page.space();
  await page.waitNotice("is pinned");
  await page.tabTo(`Remove ${ID} 1.0.0`);
  await page.enter();
  await page.waitDialog(`${ID} 1.0.0 is pinned`);
  await page.escape();
  await page.waitNoDialog();
  await until("focus to return to the button", async () => (await page.run(`document.activeElement.getAttribute("aria-label")`)) === `Remove ${ID} 1.0.0`);
  await page.run(`document.querySelector('[aria-label="Pin ${ID} 1.0.0"]').click()`);
  await page.waitNotice("is not pinned any more");

  step("a theme is reviewed again before it is used");
  await page.run(`document.querySelector('[aria-label="Use ${ID} 1.0.0"]').click()`);
  await page.waitDialog("Use Midnight?");
  assert.ok((await page.dialog()).includes("system.audio.write"));
  await page.run(`document.querySelector(".dialog .metal").click()`);
  await page.waitNotice("Midnight 1.0.0 is in use in the profile default.");
  await page.waitNoDialog();
  assert.match(await page.text('.theme[data-use="active"]'), /In use/);

  step("exporting writes a new file");
  await page.run(`document.querySelector('[aria-label="Export ${ID} 1.0.0"]').click()`);
  await page.waitNotice("Exported to");
  const exported = (await page.text(".notice")).replace(/^Exported to /, "").trim();
  assert.deepEqual(readFileSync(exported), readFileSync(first));
  rmSync(exported);

  step("removing a used theme names its profiles and offers the default theme");
  await page.run(`document.querySelector('[aria-label="Remove ${ID} 1.0.0"]').click()`);
  await page.waitDialog(`Remove ${ID} 1.0.0?`);
  assert.equal(await page.text(".profiles"), "default");
  draw(await page.picture(), "removal");
  await accessible(page, "the question before a theme is removed");
  await page.run(`document.querySelector(".dialog .metal").click()`);
  await page.waitNotice("No longer used by default");
  await page.waitNoDialog();
  const left = glint(home, "theme", "list").packages;
  assert.deepEqual(left.map((entry) => entry.id), [ID, "official.default"]);
  assert.equal(left[0].version, "2.0.0");

  step("the welcome page says what the core, glint doctor and Windows say");
  await page.open("Home");
  await page.waitWords("Ready, offline");
  const welcomeText = await page.words();
  console.log(welcomeText);
  const doctorSays = (id) => glint(home, "doctor").checks.find((check) => check.id === id).message;
  const { capabilities, versions } = glint(home, "doctor");
  const before = desktop();
  console.log(`Windows says: ${JSON.stringify(before)}`);
  for (const text of [
    "Windows",
    `${capabilities.usable} / ${capabilities.advertised}`,
    `glint doctor says: ${doctorSays("capabilities")}.`,
    "official.default",
    "Panel",
    "Closing this window only closes the window. Glint keeps running.",
  ]) {
    assert.ok(welcomeText.includes(text), `the welcome page says "${text}"`);
  }
  const vitals = await page.run(`[...document.querySelectorAll(".page:not([hidden]) .vitals strong")].map((e) => e.innerText)`);
  assert.deepEqual(vitals, ["Windows", String(before.screens), `${capabilities.usable} / ${capabilities.advertised}`]);
  await fits(page, "Welcome", mode);
  await page.press("Start");
  await until("Home after the welcome page", async () => (await page.text(".page:not([hidden]) h1")).startsWith("Home"));
  await page.waitFocus("Home");

  step("Discover lists what was listed the last time while no registry answers");
  await page.open("Discover");
  await page.waitWords("Not reachable. 3 themes in the list from 2 days ago.");
  const discover = await page.words();
  console.log(discover);
  for (const text of ["Offline", "Mono", "Not for Windows", "By official, as its ID says. Not verified.", "From official, which calls itself “Fixture library”", "Choose a file", "GLINT_REGISTRY_"]) {
    assert.ok(discover.includes(text), `the Discover page says "${text}"`);
  }
  assert.ok(await page.run(`document.querySelector('[aria-label="Get Carbon 1.0.0"]').matches(":disabled")`), "a theme for another system cannot be picked");
  await page.tabTo("Search the lists");
  await page.send("Input.insertText", { text: "mono" });
  await page.waitWords("1 theme found.");
  await page.tabTo("Get Mono 1.0.0");
  await page.enter();
  await page.waitNotice("Mono was not downloaded. Nothing changed.");
  assert.equal(await page.dialog(), "");

  step("what a registry says stays text, and only a picture that is one is shown");
  await page.press("Picture of Mono 1.0.0");
  const seen = () => page.run(`(() => { const image = document.querySelector(".preview img"); return image && [image.naturalWidth, image.naturalHeight, image.src.slice(0, 5)].join(" "); })()`);
  await until("the picture of Mono", async () => (await seen()) === "48 32 blob:");
  await page.tabTo("Search the lists");
  await page.run(`document.activeElement.select()`);
  await page.send("Input.insertText", { text: "trap" });
  const trap = '<img src=x onerror="window.trapped=1">Trap';
  await page.waitWords(trap);
  assert.equal(await page.run("window.trapped"), undefined);
  await page.press(`Picture of ${trap} 1.0.0`);
  await page.waitWords("50000 x 50000 pixels");
  assert.equal(await seen(), null);

  step("an address is asked in a dialog, which says why nothing came of it");
  await page.press("Use an address");
  await page.waitDialog("Which address?");
  await page.run(`document.querySelector(".dialog input").focus()`);
  await page.send("Input.insertText", { text: "https://github.com/someone/theme.git" });
  draw(await page.picture(), "an address");
  await page.press("Look there");
  await until("the reason", async () => /GLINT_(REGISTRY|SOURCE)_/.test(await page.dialog()));
  console.log(await page.dialog());
  await page.escape();
  await page.waitNoDialog();
  await fits(page, "Discover", mode);

  step("Integrations shows the adapter, the surfaces and the permissions as the core has them");
  await page.open("Integrations");
  await page.waitWords(doctorSays("capabilities"));
  const integrations = await page.words();
  console.log(integrations);
  assert.ok(integrations.includes(capabilities.adapter));
  assert.ok(integrations.includes("official.default"));
  const { surfaces: bundled } = JSON.parse(readFileSync(join(import.meta.dirname, "../../../themes/default/glint.json"), "utf8"));
  assert.equal(await page.run(`document.querySelector('[aria-label="Surfaces"]').children.length`), Object.keys(bundled).length);
  await fits(page, "Integrations", mode);

  step("a profile is made, given another theme for its panel and used");
  const profiles = () => glint(home, "profile", "list").profiles;
  const mixed = () => profiles().find((profile) => profile.id === "work");
  await page.open("Customize");
  await page.press("New profile");
  await page.waitDialog("New profile");
  await page.run(`document.querySelector(".dialog input").focus()`);
  await page.send("Input.insertText", { text: "work" });
  await page.press("The theme that comes with Glint");
  await page.waitNotice("work is created. It is not in use until you choose it.");
  await page.waitNoDialog();
  assert.equal(mixed().active, false);
  assert.deepEqual(mixed().surfaces, []);
  await page.press("Change Panel of work");
  await page.waitDialog("Panel from which theme?");
  draw(await page.picture(), "a surface from another theme");
  await accessible(page, "the choice of a theme");
  await page.press(`Midnight 2.0.0 (${ID})`);
  await page.waitNotice(`Panel of work comes from ${ID} 2.0.0 now.`);
  await page.waitNoDialog();
  assert.deepEqual(mixed().surfaces, [{ surface: "panel", theme: { id: ID, version: "2.0.0" } }]);
  assert.equal(profiles().find((profile) => profile.active).id, "default", "the profile in use did not change");
  // Midnight comes into use with it, so its review comes first.
  const reviewed = async (title) => {
    await page.waitDialog(title);
    const asked = await page.dialog();
    for (const text of ["Midnight 2.0.0", "Fixture Author, as the package says. Not verified.", "Unsigned.", "Local file midnight-2.0.0.glint", "Show the panel surface", "system.audio.write", "How to revoke"]) {
      assert.ok(asked.includes(text), `"${title}" says "${text}"`);
    }
    await until("focus in the dialog", () => page.run(`document.querySelector(".dialog").contains(document.activeElement)`));
  };
  await page.tabTo("Use work");
  await page.enter();
  await reviewed("Use work?");
  draw(await page.picture(), "a profile that brings a theme into use");
  await page.escape();
  await page.waitNoDialog();
  assert.equal(mixed().active, false, "closing the review uses nothing");
  await until("focus to return to the button", async () => (await page.run(`document.activeElement.getAttribute("aria-label")`)) === "Use work");
  await page.press("Use work");
  await reviewed("Use work?");
  await page.press("Use this profile");
  await page.waitNotice("work is in use.");
  await page.waitNoDialog();
  await page.waitFocus(mixed().name);
  assert.equal(mixed().active, true);
  assert.equal(await page.text(".page:not([hidden]) .headline"), mixed().name);
  await fits(page, "Customize", mode);

  step("a profile is edited on a draft, with the keyboard and the pointer, and applied as it was shown");
  const document = () => JSON.parse(readFileSync(join(home, "config", "profiles", "work", "profile.json"), "utf8"));
  assert.equal(document().layout, undefined);
  await page.press("Edit work");
  await page.waitFocus(mixed().name);
  await page.waitWords("What applying changes");
  await page.press("Panel");
  const widget = `document.querySelector('.widget[aria-pressed="true"]')`;
  const place = () => page.run(`${widget}.getAttribute("aria-label")`);
  assert.equal(await place(), "Panel: Along an edge, top, 40 high, at the edge");
  await page.run(`${widget}.focus()`);
  await page.key("ArrowDown", 40);
  await page.waitWords("Panel: along an edge, bottom, 40 high, at the edge. Before: along an edge, top, 40 high, at the edge.");
  await page.send("Input.dispatchKeyEvent", { type: "keyDown", key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40, modifiers: 8 });
  await page.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40, modifiers: 8 });
  await until("the panel to grow", async () => (await place()).includes("48 high"));
  assert.equal(document().layout, undefined, "a draft stores nothing");
  // A look at another page, by the sidebar or because a file arrives, keeps the draft.
  const draft = await place();
  await page.open("Home");
  await page.open("Customize");
  await until("the draft to be there again", async () => (await place()) === draft);
  await page.waitWords("Panel: along an edge, bottom, 48 high, at the edge. Before: along an edge, top, 40 high, at the edge.");
  assert.notEqual(await page.run("document.activeElement.tagName"), "H2", "the focus is not taken");
  await fits(page, "Profile editor", mode);
  // Drag it to the left side of the small monitor, held beside the grip in its middle that resizes it.
  const spot = await page.run(`(() => { ${widget}.scrollIntoView({ block: "center" }); const w = ${widget}.getBoundingClientRect(); const m = document.querySelector(".monitor").getBoundingClientRect(); return { x: w.x + w.width / 4, y: w.y + w.height / 2, left: m.x + 4, middle: m.y + m.height / 2 }; })()`);
  const mouse = (type, x, y) => page.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
  await mouse("mousePressed", spot.x, spot.y);
  await mouse("mouseMoved", (spot.x + spot.left) / 2, spot.middle);
  await mouse("mouseMoved", spot.left, spot.middle);
  assert.match(await place(), /left, 48 wide/, "it snaps while it is dragged");
  draw(await page.picture(), "dragging a panel to the left");
  await mouse("mouseReleased", spot.left, spot.middle);
  await page.waitWords("Panel: along an edge, left, 48 wide, at the edge.");
  await page.press("Undo");
  await until("the step before", async () => (await place()).includes("bottom, 48 high"));
  await until("the draft to be checked", () => page.run(`[...document.querySelectorAll(".page:not([hidden]) button")].find((e) => e.innerText.trim() === "Apply").matches(":enabled")`));
  await page.press("Apply");
  await page.waitNotice("work is saved and in use as you see it here.");
  assert.deepEqual(document().layout, { panel: { kind: "edge", anchor: "bottom", margin: 0, height: 48 } });
  assert.equal(mixed().active, true);
  await page.press("All profiles");
  await until("focus on the way back in", async () => (await page.run(`document.activeElement.getAttribute("aria-label")`)) === "Edit work");
  // A theme that is in use already asks nothing; a new one does, at once in the same dialog.
  await page.press("Change Panel of work");
  await page.waitDialog("Panel from which theme?");
  await page.press(await page.run(`[...document.querySelectorAll(".dialog .choice")].map((e) => e.innerText).find((e) => e.startsWith("The profile's own theme"))`));
  await page.waitNotice("Panel of work comes from the profile's own theme now.");
  await page.waitNoDialog();
  assert.deepEqual(mixed().surfaces, []);
  await page.press("Change Panel of work");
  await page.waitDialog("Panel from which theme?");
  await page.press(`Midnight 2.0.0 (${ID})`);
  await reviewed("Change Panel of work?");
  assert.deepEqual(mixed().surfaces, [], "nothing changed before the answer");
  await page.press("Change it");
  await page.waitNotice(`Panel of work comes from ${ID} 2.0.0 now.`);
  await page.waitNoDialog();
  assert.equal(mixed().surfaces.length, 1);
  // The same name again is refused, and nothing changes.
  const kept = profiles();
  await page.press("New profile");
  await page.waitDialog("New profile");
  await page.run(`document.querySelector(".dialog input").focus()`);
  await page.send("Input.insertText", { text: "work" });
  await page.press("The theme that comes with Glint");
  await page.waitNotice("GLINT_INSTALL_PROFILE_EXISTS");
  await page.waitNoDialog();
  assert.deepEqual(profiles(), kept);

  step("Settings shows what is in effect, saves a redacted report and turns safe mode on");
  await page.open("Settings");
  await page.waitWords(`running (process ${core.pid})`);
  await page.waitWords(doctorSays("database"));
  const settings = await page.words();
  console.log(settings);
  for (const text of ["Glint has no telemetry", "https://github.com/Astraive/glint-library.git", "every 1 day", versions.glint]) {
    assert.ok(settings.includes(text), `the settings say "${text}"`);
  }
  assert.ok(await page.run(`[...document.querySelectorAll(".page:not([hidden]) button")].find((e) => e.innerText === "Undo interrupted change").matches(":disabled")`), "there is nothing to undo");
  await fits(page, "Settings", mode);
  await page.press("Save a report");
  await page.waitNotice("Saved to");
  const saved = (await page.text(".notice")).match(/^Saved to (.*)\. Look through/)[1];
  const report = readFileSync(saved, "utf8");
  rmSync(saved);
  console.log(`${saved}: ${report.length} characters`);
  assert.equal(JSON.parse(report).report.redacted, true);
  for (const own of [userInfo().username, hostname(), work, home]) {
    assert.ok(!report.toLowerCase().includes(JSON.stringify(own).slice(1, -1).toLowerCase()), "the report names nobody and no folder");
  }
  await page.press("Safe mode");
  await page.waitDialog("Turn on safe mode?");
  await page.press("Turn on");
  await page.waitNotice("Safe mode is on, with official.default");
  await page.waitNoDialog();
  assert.equal(profiles().find((profile) => profile.active).id, "safe-mode");
  assert.deepEqual(mixed(), { ...kept.find((profile) => profile.id === "work"), active: false }, "safe mode leaves the profiles alone");
  await page.press("Show the welcome page");
  await page.waitFocus("Welcome to Glint");
  await page.press("Start");
  await page.waitFocus("Home");
  await page.open("Installed");

  step("Preview shows installed themes on a simulated desktop, in a window that can call nothing");
  const used = () => profiles().find((profile) => profile.active).id;
  const real = { desktop: desktop(), profiles: profiles(), installed: installed() };
  assert.equal(used(), "safe-mode");
  await page.open("Preview");
  await page.waitWords("This is a simulation.");
  const stage = await Page.open(PORT + 1);
  await until("the default theme on the stage", () => stage.run(`document.querySelectorAll("iframe").length === 10`));
  const previewWords = await page.words();
  console.log(previewWords);
  for (const text of ["Glint Default 0.3.0", "It does not certify that the theme works on a real system", "Panel", "Launcher"]) {
    assert.ok(previewWords.includes(text), `the Preview page says "${text}"`);
  }
  const frameOf = (surface) => Page.open(PORT + 1, (entry) => entry.type === "iframe" && entry.url.includes(`${surface}`));
  const panel = await frameOf("panel");
  await until("the panel to show made-up data", () => panel.run(`document.body.innerText.trim().length > 0`));
  console.log(`the panel says: ${JSON.stringify(await panel.run("document.body.innerText"))}`);
  // Neither Glint's stage nor a theme may ask the manager for anything. A call that
  // ran would leave a profile, also where the answer does not find its way back.
  for (const [name, target] of [["stage", stage], ["theme", panel]]) {
    const answers = await target.run(`Promise.race([
      (async () => { try { return "ran " + JSON.stringify(await window.__TAURI_INTERNALS__.invoke("profile_create", { profile: "from-${name}", theme: "official.default" })); } catch (error) { return "refused: " + error; } })(),
      new Promise((done) => setTimeout(() => done("no answer"), 3000))])`);
    console.log(`the ${name} asks for profile_create: ${answers.split("\n")[0]}`);
    assert.doesNotMatch(answers, /^ran/, name);
    assert.deepEqual(profiles(), real.profiles, `the ${name} made no profile`);
  }

  step("the preview lies in its place, moves with the page and hides behind a question");
  const plate = () => page.run(`(() => { const b = document.querySelector(".screen > div").getBoundingClientRect(); return [b.left, b.top, b.right, b.bottom].map((side) => side * devicePixelRatio); })()`);
  const lies = async (title) => {
    const [seen, wanted] = [windows(title), await plate()];
    console.log(JSON.stringify({ ...seen, wanted }));
    assert.ok(seen.there && seen.owned, "the preview belongs to the manager's window");
    for (let side = 0; side < 4; side += 1) {
      const off = seen.place[side] - seen.page[side % 2] - wanted[side];
      if (Math.abs(off) > 2) return false;
    }
    return true;
  };
  await page.run(`document.querySelector(".screen").scrollIntoView({ block: "center" })`);
  await until("the preview over its place", () => lies("the manager with a preview, as Windows shows it"));
  await page.press("Change the theme");
  await page.waitDialog("Preview which theme?");
  await until("the preview to make room for a question", () => windows().place[0] < -10_000);
  await page.escape();
  await page.waitNoDialog();
  await until("the preview to come back", () => lies());
  await page.run(`document.querySelector(".page:not([hidden])").scrollTo(0, 1e6)`);
  const last = await page.run(`document.querySelector(".screen > div").getBoundingClientRect().top < document.querySelector(".page:not([hidden])").getBoundingClientRect().top`);
  if (last) await until("the preview to go with its place", () => windows().place[0] < -10_000);

  step("a theme cannot bring Glint in front of another application");
  const other = spawn("powershell", ["-NoProfile", "-Command", OTHER_APPLICATION], { stdio: "inherit" });
  processes.push(Object.assign(other, { log: "" }));
  await until("another application in front", () => windows().front === "other");
  await stage.run(`window.left = 0; navigation.addEventListener("navigate", () => { left += 1; }); document.querySelector("iframe").focus()`);
  const launcher = await frameOf("launcher");
  for (const frame of [panel, launcher]) {
    await frame.run(`for (let i = 0; i < 1000; i += 1) parent.postMessage({ key: "F6" }, "*")`);
  }
  await sleep(1000);
  assert.equal(await stage.run("left"), 0, "the stage does not ask for the focus");
  assert.equal(windows().front, "other");
  // Nor when the stage itself asks: the window decides, not its page.
  await stage.run(`location.href = "leave"`);
  await until("the stage to ask", () => stage.run("left === 1"));
  await sleep(500);
  assert.equal(windows().front, "other");
  const otherEnded = new Promise((done) => other.once("exit", done));
  other.kill();
  await otherEnded;

  step("the keyboard goes into the preview and back, and always reaches the ways back");
  await page.run(`document.querySelector(".page:not([hidden])").scrollTo(0, 0)`);
  for (const name of ["Theme before", "Safe mode", "Go into the preview"]) await page.tabTo(name);
  await page.enter();
  await until("the preview to have the keyboard", () => windows().front === "preview");
  assert.equal(await stage.run("document.hasFocus()"), true);
  await stage.key("F6", 117);
  await until("the manager to have it again", () => windows().front === "manager");
  await page.waitFocus("Go into the preview");
  // The same from inside a theme.
  await page.enter();
  await until("the preview to have the keyboard again", () => windows().front === "preview");
  await stage.run(`document.querySelector('iframe[title="panel"]').focus()`);
  await until("the panel to have it", () => panel.run("document.hasFocus()"));
  await panel.key("F6", 117);
  await until("the manager to have it once more", () => windows().front === "manager");

  step("surfaces, two themes and another platform");
  await page.press("Show Launcher");
  await until("the launcher on the stage", () => stage.run(`document.querySelector('iframe[title="launcher"]').style.visibility === "visible"`));
  await page.press("Hide Launcher");
  await page.press("Change what it is compared with");
  await page.waitDialog("Compare with which theme?");
  await page.press(`${ID} 2.0.0`);
  await page.waitNoDialog();
  await page.waitWords("Glint Default 0.3.0 and Midnight 2.0.0");
  await until("both on the stage", () => stage.run(`document.querySelectorAll("figure").length === 2`));
  await page.press("Change the platform");
  await page.waitDialog("Which platform?");
  await page.press("macOS");
  await page.waitNoDialog();
  await until("the other platform", async () => (await page.run(`document.querySelector('[aria-label="What the preview shows"]').innerText`)).includes("macOS"));
  await page.waitWords("What the preview noticed");
  console.log(await page.words());
  await fits(page, "Preview", mode);

  step("a theme whose renderer crashes comes back, and nobody else notices");
  await until("both on the stage again", () => stage.run(`document.querySelectorAll("figure").length === 2 && document.querySelectorAll("iframe").length === 11`));
  await page.run(`document.querySelector(".screen").scrollIntoView({ block: "center" })`);
  const crashing = await Page.open(PORT + 1, (entry) => entry.type === "iframe" && new URL(entry.url).pathname === "/panel/index.html");
  crashing.send("Page.crash").catch(() => {});
  await until("the crash to be noticed", async () => (await page.words()).includes("panel stopped working (1 times)"), 30_000);
  await until("the surface to be back", () => stage.run(`document.querySelectorAll("iframe").length === 11`));
  const revived = await Page.open(PORT + 1, (entry) => entry.type === "iframe" && new URL(entry.url).pathname === "/panel/index.html");
  await until("the page in it", async () => (await revived.run("document.body.innerText")).includes("panel"));
  assert.equal(manager.exitCode, null);
  assert.equal(core.exitCode, null);
  assert.equal(glint(home, "theme", "list").route, "daemon");

  step("a preview changes nothing; the ways back change the desktop");
  assert.deepEqual({ desktop: desktop(), profiles: profiles(), installed: installed() }, real);
  await page.press("Theme before");
  await page.waitDialog("Go back to the theme before?");
  await page.press("Go back");
  await page.waitNotice("is in use again in the profile work.");
  await page.waitNoDialog();
  assert.equal(used(), "work");
  await page.press("Safe mode");
  await page.waitDialog("Turn on safe mode?");
  await page.press("Turn on");
  await page.waitNotice("Safe mode is on, with official.default");
  await page.waitNoDialog();
  assert.equal(used(), "safe-mode");
  const address = await stage.run("location.origin");
  await page.open("Installed");
  await until("the preview to end with its page", async () => !windows().there);
  await until("its address to close", async () => fetch(address).then(() => false, () => true));

  step("the page fits, has names for every control and follows the system");
  await page.send("Accessibility.enable");
  await fits(page, "Installed", mode);
  for (const section of ["Home", "Preview", "Developer"]) {
    await page.open(section);
    if (section === "Preview") await page.waitWords("Go into the preview");
    await fits(page, section, mode);
  }
  step("the sidebar and the switches are worked with the arrow keys");
  await page.open("Installed");
  await page.tabTo("Installed");
  await page.key("ArrowDown", 40);
  await until("the next section", async () => (await page.run(`document.activeElement.innerText.trim()`)) === "Customize");
  await page.key("ArrowUp", 38);
  await page.enter();
  await until("Installed again", () => page.run(`document.querySelector('.nav-item[aria-selected="true"]').innerText.trim() === "Installed"`));
  await page.tabTo("System");
  await page.key("ArrowRight", 39);
  await until("the light scheme", () => page.run(`document.querySelector(".scheme [data-checked]").innerText === "Light"`));
  await page.key("ArrowLeft", 37);
  await until("the system's scheme", () => page.run(`document.querySelector(".scheme [data-checked]").innerText === "System"`));
  await page.send("Emulation.setDeviceMetricsOverride", { width: 1100, height: 720, deviceScaleFactor: 1, mobile: false });
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
  await sleep(1500);
  const dark = await page.picture();
  draw(dark, "dark");
  assert.ok(light(dark.at(0.4, 0.02)) < 0.3, "the dark scheme is dark");
  if (mode === "drawn") assertMonochrome(dark);
  await page.send("Emulation.clearDeviceMetricsOverride");
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  assert.equal(await page.run(`parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--glint-motion-duration-slow"))`), 0);
  await until("the motion switch to follow", async () => (await page.text(".motion-switch")).includes("off in system settings"));
  await page.send("Emulation.setEmulatedMedia", { features: [] });

  step("the window goes nowhere else and refuses what is not listed");
  const refusals = () => manager.log.split("\n").filter((line) => line.includes("_REFUSED"));
  const origin = await page.run("location.origin");
  assert.equal(origin, "http://tauri.localhost");
  await page.run(`location.href = "https://example.com/private?token=1"`);
  await until("the refused navigation in the log", () => refusals().length === 1);
  assert.equal(await page.run(`window.open("https://example.com/")`), null);
  await until("the refused window in the log", () => refusals().length === 2);
  await page.run(`(() => { const a = document.createElement("a"); a.href = "https://example.org/"; a.target = "_blank"; document.body.append(a); a.click(); a.remove(); })()`);
  await until("the refused link in the log", () => refusals().length === 3);
  assert.deepEqual(refusals().map((line) => line.trim()), [
    "glint-desktop: GLINT_DESKTOP_NAVIGATION_REFUSED: refused a navigation to https://example.com",
    "glint-desktop: GLINT_DESKTOP_NEW_WINDOW_REFUSED: refused a new window for https://example.com",
    "glint-desktop: GLINT_DESKTOP_NEW_WINDOW_REFUSED: refused a new window for https://example.org",
  ]);
  assert.equal(await page.run("location.origin"), origin);
  const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
  assert.equal(targets.filter((target) => target.type === "page").length, 1);
  for (const command of ["theme_format_disk", "plugin:event|listen", "plugin:webview|create_webview_window"]) {
    const answer = await page.run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, {}).then(() => "ran", (error) => String(error))`);
    assert.match(answer, /not allowed/, command);
    console.log(`${command}: ${answer.split("\n")[0]}`);
  }
  console.log(refusals().join("\n"));

  step("closing the manager leaves no copy of a file, and the core running");
  const copies = () => readdirSync(temporary).filter((name) => name.startsWith("glint-manager-"));
  assert.deepEqual(copies(), [], "files that were installed, refused or not wanted leave no copy");
  await page.choose(first);
  await page.waitDialog("Install Midnight?");
  assert.equal(copies().length, 1);
  const closed = new Promise((done) => manager.once("exit", done));
  // Asks the window to close, like its own button.
  spawnSync("taskkill", ["/PID", String(manager.pid)], { stdio: "inherit" });
  await Promise.race([closed, sleep(20_000).then(() => Promise.reject(new Error("the manager did not close")))]);
  assert.deepEqual(copies(), []);
  assert.equal(glint(home, "theme", "list").route, "daemon");

  step("stopping Glint in Settings leaves the Windows desktop as it was");
  start("glint-desktop", [], { env });
  const again = await Page.open();
  await until("Home at once", async () => (await again.text(".page:not([hidden]) h1")).startsWith("Home"));
  await again.open("Settings");
  await again.waitWords(`running (process ${core.pid})`);
  const stopped = new Promise((done) => core.once("exit", done));
  await again.press("Stop Glint");
  await again.waitDialog("Stop Glint?");
  await again.press("Stop Glint");
  assert.equal(await Promise.race([stopped, sleep(20_000).then(() => "still running")]), 0);
  await again.waitWords("not running");
  await again.waitNotice("Glint is stopping.");
  const after = desktop();
  console.log(`Windows says: ${JSON.stringify(after)}`);
  assert.deepEqual(after, before, "the taskbar and the working area are as before");

  step("Customize can ask again once a core runs");
  await again.open("Customize");
  await again.waitWords("Daemon unavailable");
  const next = start("glint-daemon", [], { env });
  await until("the next core", () => next.log.includes("ipc listening"));
  await again.press("Check again");
  await again.waitWords("Everything from official.default");

  assert.deepEqual(mistakes, [], "everybody can use every page and question");
  console.log("\nPASS: the manager works in its real window");
}

try {
  await main();
} catch (error) {
  for (const child of processes) console.log(`-- ${child.spawnfile}\n${child.log}`);
  throw error;
} finally {
  for (const child of processes.reverse()) child.kill();
  await sleep(1000);
  try {
    rmSync(work, { recursive: true, force: true });
  } catch (error) {
    // Installed packages are sealed against deletion.
    console.log(`left behind: ${work} (${error.code})`);
  }
}
