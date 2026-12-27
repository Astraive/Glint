// `glint theme preview` and `glint theme dev` in a real browser: the default theme
// with made-up data (RND-007), another platform (CRT-006), an edit (CRT-005), a
// hostile theme (RND-006), a person's accessibility settings against every theme
// (A11Y-004) and themes whose renderer dies or hangs (RND-004).
//
//   node apps/cli/tests/browser/preview.mjs <folder with glint>
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { launch } from "../../../../packages/theme-build/browser.mjs";

const glint = resolve(process.argv[2] ?? "target/debug", "glint");
const repository = fileURLToPath(new URL("../../../../", import.meta.url));
const axe = readFileSync(createRequire(join(repository, "themes/default/package.json")).resolve("axe-core/axe.min.js"), "utf8");
const work = mkdtempSync(join(tmpdir(), "glint-preview-"));
const step = (text) => console.log(`\n== ${text}`);

/** Starts a preview; `url` is where it is. */
async function start(command, folder, ...options) {
  const child = spawn(glint, ["theme", command, folder, ...options], { stdio: ["pipe", "pipe", "inherit"] });
  let text = "";
  const url = await new Promise((done, fail) => {
    child.stdout.on("data", (data) => {
      text += data;
      const found = /open\s+(http:\S+)/.exec(text);
      if (found && text.includes("Press Enter")) done(found[1]);
    });
    child.once("exit", (code) => fail(new Error(`glint ended (${code}): ${text}`)));
  });
  console.log(text.replace(url, "http://127.0.0.1/..."));
  return {
    url,
    state: async () => (await fetch(`${url}state`)).json(),
    stop: async () => {
      const ended = new Promise((done) => child.once("exit", done));
      child.stdin.end("\n");
      assert.equal(await ended, 0);
    },
  };
}

function theme(name, surfaces, files) {
  const folder = join(work, name);
  const manifest = {
    schemaVersion: 1,
    kind: "theme",
    id: `dev.example.${name}`,
    name,
    version: "1.0.0",
    author: { name: "Fixture Author" },
    license: "MIT",
    compatibility: { glint: ">=0.0.0", platforms: ["windows", "linux", "macos"] },
    renderer: { kind: "glint-web", entrypointVersion: 1 },
    optionalCapabilities: ["surface.panel", "surface.launcher", "system.audio.write", "system.audio.read"],
    surfaces: Object.fromEntries(surfaces.map((id) => [id, { entry: `${id}.html` }])),
  };
  const page = (id) =>
    `<!doctype html><html lang="en"><head><title>${id}</title><script src="${id}.js"></script></head><body><p>${id} of ${name}</p></body></html>`;
  const all = {
    "glint.json": JSON.stringify(manifest),
    ...Object.fromEntries(surfaces.flatMap((id) => [[`${id}.html`, page(id)], [`${id}.js`, ""]])),
    ...files,
  };
  for (const [file, text] of Object.entries(all)) {
    mkdirSync(dirname(join(folder, file)), { recursive: true });
    writeFileSync(join(folder, file), text);
  }
  return folder;
}

const waitFor = async (what, check, seconds = 20) => {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(100)) {
    const value = await check();
    if (value) return value;
  }
  throw new Error(`gave up waiting for ${what}`);
};
const refusedFor = async (preview, what) => (await preview.state()).refused.find((line) => line.what === what);

const size = { width: 1500, height: 900 };

/** The stage, once it has frames: each frame gets another number when a stage opens. */
async function openStage(browser, preview) {
  const stage = await browser.open(preview.url, size);
  await stage.until(`document.querySelector("iframe")`);
  return stage;
}

async function sample(browser) {
  step("the default theme shows made-up data, and nothing native happens");
  const preview = await start("preview", join(repository, "themes/default"), "--platform", "linux:hyprland");
  const stage = await openStage(browser, preview);
  const panel = await browser.frame("/dist/panel/index.html");
  // Volume and battery: each reading comes by itself.
  for (const percent of [30, 80]) await panel.until(`document.body.innerText.includes("${percent} %")`);
  console.log(JSON.stringify(await panel.text()));
  const workspaces = `[...document.querySelectorAll("[aria-label^='Workspace ']")]`;
  assert.equal(await panel.evaluate(`${workspaces}.length`), 3);
  await panel.evaluate(`${workspaces}[1].click()`);
  const refused = await waitFor("the refusal", () => refusedFor(preview, "desktop.workspaces.switch"));
  assert.equal(refused.reason, "permission-denied");
  await stage.until(`document.querySelector("#refused").innerText.includes("desktop.workspaces.switch: permission-denied")`);
  assert.equal(await panel.evaluate(`${workspaces}[0].getAttribute("aria-current")`), "true");

  // A control can be tried when somebody wants that; the reading is still made up.
  await stage.evaluate(`document.querySelector("#simulate").click()`);
  await waitFor("the switch", async () => (await preview.state()).simulate);
  await panel.evaluate(`${workspaces}[1].click()`);
  await panel.until(`${workspaces}[1].getAttribute("aria-current") === "true"`);

  // The theme opens its launcher, Escape closes it, and F6 leads out of it.
  const launcherShown = async () => (await preview.state()).desktops[0].frames.find((frame) => frame.surface === "launcher").shown;
  await panel.evaluate(`document.querySelector("main button").click()`);
  await waitFor("the launcher", launcherShown);
  await stage.until(`document.activeElement.title === "launcher"`);
  await stage.key("Escape");
  await waitFor("the launcher to close", async () => !(await launcherShown()));
  await stage.until(`document.activeElement === document.body`);
  await stage.key("F6");
  await stage.until(`document.activeElement.id === "platform"`);

  step("another platform disables what it lacks and says so");
  await stage.evaluate(`(() => { const e = document.querySelector("#platform"); e.value = "macos"; e.dispatchEvent(new Event("change")); })()`);
  await waitFor("macOS", async () => (await preview.state()).platform === "macos");
  await stage.until(`document.querySelector("#warnings").innerText.includes("desktop.workspaces.switch, which is missing here")`);
  const mac = await waitFor("the panel on macOS", async () => {
    const id = (await preview.state()).desktops[0].frames.find((frame) => frame.surface === "panel").id;
    return browser.frame(`panel/index.html?frame=${id}`);
  });
  await mac.until(`document.body.innerText.includes("%")`);
  assert.equal(await mac.evaluate(`${workspaces}.length`), 0, "no workspaces on macOS");
  assert.match(await stage.evaluate(`document.querySelector("#disclaimer").innerText`), /does not certify/);
  assert.deepEqual(stage.problems, []);
  await stage.close();
  await preview.stop();
}

async function edits(browser) {
  step("an edit loads one surface again and leaves the other document alone");
  const folder = theme("edited", ["panel", "launcher"], {});
  const preview = await start("dev", folder);
  const stage = await openStage(browser, preview);
  const panel = await browser.frame("/panel.html");
  const launcher = await browser.frame("/launcher.html");
  for (const page of [panel, launcher]) await page.evaluate("window.mark = 1");
  writeFileSync(join(folder, "launcher.html"), `<!doctype html><html lang="en"><title>launcher</title><p>edited</p></html>`);
  const again = await waitFor("the edit", async () => {
    const id = (await preview.state()).desktops[0].frames.find((frame) => frame.surface === "launcher").id;
    return !launcher.url.endsWith(`=${id}`) && browser.frame(`launcher.html?frame=${id}`);
  });
  await again.until(`document.body.innerText.includes("edited")`);
  assert.equal(await again.evaluate("window.mark"), undefined);
  assert.equal(await panel.evaluate("window.mark"), 1, "the panel was not loaded again");
  await stage.close();
  await preview.stop();
}

/** What the page of a hostile theme tries. Every line has to say that it failed. */
const ATTEMPTS = (listener) => `
  const results = {};
  const attempt = async (name, run) => {
    try { results[name] = await run(); } catch (error) { results[name] = "blocked: " + error.name; }
  };
  const loads = (tag, properties) => new Promise((done) => {
    const made = Object.assign(document.createElement(tag), properties);
    made.onload = () => done("LOADED");
    made.onerror = () => done("blocked");
    document.body.append(made);
    setTimeout(() => done("blocked: nothing"), 2000);
  });
  window.attack = async () => {
    await attempt("read the stage", () => String(parent.document.body));
    await attempt("read the stage's address", () => parent.location.href);
    await attempt("call the stage's functions", () => String(parent.fetch));
    await attempt("move the stage", () => { top.location.href = "${listener}/top"; return "asked"; });
    await attempt("open a window", () => String(window.open("${listener}/popup")));
    await attempt("follow a link", () => {
      const link = Object.assign(document.createElement("a"), { href: "${listener}/link", target: "_blank" });
      document.body.append(link); link.click(); return "asked";
    });
    await attempt("send a form", () => {
      const form = Object.assign(document.createElement("form"), { action: "${listener}/form", method: "post" });
      document.body.append(form); form.submit(); return "asked";
    });
    await attempt("fetch", async () => { await fetch("${listener}/fetch", { mode: "no-cors" }); return "SENT"; });
    await attempt("beacon", () => (navigator.sendBeacon("${listener}/beacon", "x") ? "asked" : "blocked"));
    await attempt("remote script", () => loads("script", { src: "${listener}/script.js" }));
    await attempt("remote image", () => loads("img", { src: "${listener}/image.png" }));
    await attempt("inline script", () => { document.body.append(Object.assign(document.createElement("script"), { textContent: "window.ran = 1" })); return window.ran ? "RAN" : "blocked"; });
    await attempt("eval", () => (0, eval)("'RAN'"));
    await attempt("camera", async () => { await navigator.mediaDevices.getUserMedia({ video: true }); return "GIVEN"; });
    await attempt("change the host object", () => { "use strict"; window.glintHost = {}; return window.glintHost.post ? "blocked" : "REPLACED"; });
    return results;
  };
  // The real port, as the SDK finds it, and what it answered.
  window.answers = [];
  window.ask = (method, params = {}, id = crypto.randomUUID()) => new Promise((done) => {
    glintHost.onmessage = (text) => { const answer = JSON.parse(text); window.answers.push(answer); if (answer.requestId === id) done(answer); };
    glintHost.post(JSON.stringify({ version: 1, requestId: id, method, params }));
    setTimeout(() => done({ error: { kind: "silence" } }), 3000);
  });
`;

async function hostile(browser) {
  step("a hostile theme reaches nothing but its own page");
  const reached = [];
  const server = createServer((request, response) => {
    reached.push(request.url);
    response.end();
  });
  server.on("connection", () => reached.push("a connection"));
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const listener = `http://127.0.0.1:${server.address().port}`;
  const folder = theme("hostile", ["panel", "launcher"], {});
  // The checks of an import refuse most of this text, so it comes in afterwards, as
  // something that got past them would.
  const preview = await start("preview", folder);
  const stage = await openStage(browser, preview);
  const panel = await browser.frame("/panel.html");
  const launcher = await browser.frame("/launcher.html");
  await panel.evaluate(ATTEMPTS(listener));
  await launcher.evaluate(ATTEMPTS(listener));
  const before = await browser.targets();
  const results = await panel.evaluate("attack()");
  console.log(results);
  for (const [name, result] of Object.entries(results)) assert.match(result, /^(blocked|asked|null)/, name);
  await sleep(1000);
  assert.equal(await stage.evaluate("location.href"), preview.url, "the stage is where it was");
  assert.deepEqual(await browser.targets(), before, "no window, no other page");
  assert.deepEqual(reached, [], "nothing left the page");

  step("tampering with the page gives no command that was not allowed");
  // Everything the page can reach is replaced, as a hostile script would do first.
  await panel.evaluate(`(() => {
    const post = parent.postMessage;
    window.sent = [];
    Object.defineProperty(window, "glintReceive", { value: () => {}, configurable: true });
  })()`).then(() => assert.fail("glintReceive was replaced"), (error) => console.log(String(error).split("\n")[0]));
  const { value: before_ } = await panel.evaluate(`ask("events.snapshot", { topics: ["audio"] })`);
  for (const [method, params, kind] of [
    ["system.audio.set", { percent: 99 }, "permission-denied"],
    ["system.audio.set", { percent: 99, package: "official.default" }, "unsupported"],
    ["desktop.workspaces.switch", { index: 2 }, "permission-denied"],
    ["shell.exec", { command: "calc" }, "unsupported"],
    ["apps.launch", { id: "calc", arguments: ["https://example.com"] }, "unsupported"],
    ["theme.storage.get", { key: "../../official.default/x" }, "unsupported"],
    ["surfaces.toggle", { id: "dock" }, "permission-denied"],
  ]) {
    const { error } = await panel.evaluate(`ask(${JSON.stringify(method)}, ${JSON.stringify(params)})`);
    assert.equal(error?.kind, kind, method);
    assert.ok(await refusedFor(preview, method), `${method} is logged`);
  }
  const { value: after } = await panel.evaluate(`ask("events.snapshot", { topics: ["audio"] })`);
  assert.deepEqual(after, before_, "nothing changed");

  step("another page's token and a made-up one are worth nothing");
  const request = JSON.stringify({ version: 1, requestId: "stolen", method: "theme.context.get", params: {} });
  // The launcher runs the panel's own script and posts texts past its port.
  const number = new URL(panel.url).searchParams.get("frame");
  await launcher.evaluate(`new Promise((done) => {
    const script = Object.assign(document.createElement("script"), { src: "/.glint/frame.js?frame=${number}" });
    script.onload = script.onerror = done;
    document.head.append(script);
  })`);
  const denials = async () => (await refusedFor(preview, "theme.context.get"))?.count ?? 0;
  await launcher.evaluate(`parent.postMessage({ text: "glint.bridge ${"0".repeat(32)} " + ${JSON.stringify(request)} }, "*")`);
  await waitFor("the denied token", async () => (await denials()) === 1);
  // That script made a new document token for the panel; the panel's old one is over.
  const replayed = await panel.evaluate(`ask("theme.context.get")`);
  assert.equal(replayed.error.kind, "permission-denied");
  assert.equal(await denials(), 2);

  step("a page without a frame of its own has no bridge and no WebRTC");
  await launcher.evaluate(`setTimeout(() => { location.href = "/launcher.html"; }, 0)`);
  await launcher.until(`location.search === "" && document.readyState === "complete"`);
  assert.deepEqual(await launcher.evaluate(`[typeof RTCPeerConnection, typeof glintHost]`), ["undefined", "undefined"]);
  // Back to where it was, for what comes next.
  await launcher.evaluate(`setTimeout(() => { location.href = ${JSON.stringify(launcher.url)}; }, 0)`);
  await launcher.until(`location.search !== "" && document.readyState === "complete"`);

  step("a theme that says F6 by itself does not move the person");
  await stage.evaluate(`document.querySelector("#simulate").focus()`);
  for (const frame of [panel, launcher]) {
    await frame.evaluate(`for (let i = 0; i < 1000; i += 1) parent.postMessage({ key: "F6" }, "*")`);
  }
  await sleep(500);
  assert.equal(await stage.evaluate("document.activeElement.id"), "simulate");

  step("a flood costs only the page that sends it");
  await launcher.evaluate(`for (let i = 0; i < 20000; i += 1) glintHost.post('{"version":1,"requestId":"f' + i + '","method":"theme.tokens.get","params":{}}')`);
  await waitFor("the flood in the log", async () => (await preview.state()).refused.some(({ reason, what, count }) => reason === "too-many" && what === "requests" && count > 1000));
  const started = Date.now();
  await stage.evaluate(`document.querySelector('[aria-label="Show launcher"]').click()`);
  await waitFor("the stage to answer", async () => (await preview.state()).desktops[0].frames.some((f) => f.surface === "launcher" && f.shown));
  console.log(`the stage answered after ${Date.now() - started} ms; ${JSON.stringify((await preview.state()).refused)}`);
  assert.ok(Date.now() - started < 5000);
  assert.deepEqual(reached, []);
  await stage.close();
  await preview.stop();
  server.close();
}

/** Everything on a page that is cut off, hangs out or still moves. */
const LOOK = `(() => {
  const text = (e) => [...e.childNodes].some((node) => node.nodeType === 3 && node.data.trim() !== "");
  const spoken = (e) => e.closest(".spoken, title, script, style") !== null;
  const said = [...document.querySelectorAll("body *")].filter((e) => text(e) && !spoken(e) && e.checkVisibility());
  const scrolls = (e) => { for (let at = e; at; at = at.parentElement) if (/auto|scroll/.test(getComputedStyle(at).overflowY)) return true; return false; };
  const cut = said.filter((e) => {
    const box = e.getBoundingClientRect();
    const inner = document.createRange();
    inner.selectNodeContents(e);
    const words = inner.getBoundingClientRect();
    const out = words.right > innerWidth + 1 || words.left < -1 || ((words.bottom > innerHeight + 1 || words.top < -1) && !scrolls(e));
    return out || (getComputedStyle(e).overflowX !== "visible" && words.width > box.width + 1);
  });
  const root = getComputedStyle(document.documentElement);
  return {
    cut: cut.map((e) => e.tagName.toLowerCase() + ": " + e.innerText.slice(0, 40)),
    // Longer than a moment. An engine does not play what is out of sight, so whether it
    // is over by now says nothing.
    moving: document.getAnimations().filter((it) => it.effect.getComputedTiming().endTime > 1).map((it) => it.animationName ?? it.transitionProperty),
    duration: root.getPropertyValue("--glint-motion-duration-normal").trim(),
    size: parseFloat(root.getPropertyValue("--glint-font-size-base")),
  };
})()`;

async function needs(browser) {
  step("what a person asked their system for wins over every theme");
  // A theme that says the opposite of each setting, also with rules that are `!important`
  // and more exact than those of the settings.
  const stubborn = theme("stubborn", ["panel", "launcher"], {
    "own.css": `:root { --glint-motion-duration-normal: 900ms; --glint-font-size-base: 10px; --glint-text-secondary: #5a5c61; --glint-background-default: #101114; }
      :root:root { --glint-motion-duration-normal: 900ms !important; --glint-font-size-base: 9px !important; }
      body { margin: 0; background: var(--glint-background-default); color: var(--glint-text-secondary); font-size: var(--glint-font-size-base); }
      p { animation: pulse 700ms infinite !important; } @keyframes pulse { to { opacity: 0.99; } }`,
    ...Object.fromEntries(["panel", "launcher"].map((id) => [`${id}.html`, `<!doctype html><html lang="en"><head><title>${id}</title><link rel="stylesheet" href="own.css"><script src="${id}.js"></script></head><body><main><p>${id}</p></main></body></html>`])),
    "panel.js": `document.documentElement.style.setProperty("--glint-font-size-base", "9px");`,
  });
  const declared = join(work, "declared");
  const made = spawnSync(glint, ["theme", "create", "--template", "declarative", "declared"], { cwd: work, encoding: "utf8" });
  assert.equal(made.status, 0, made.stderr);
  // The examples that are built, or need no build.
  const examples = join(repository, "examples");
  const samples = existsSync(examples)
    ? readdirSync(examples, { withFileTypes: true })
        .filter((entry) => entry.isDirectory() && (existsSync(join(examples, entry.name, "dist")) || !existsSync(join(examples, entry.name, "src"))))
        .map((entry) => join(examples, entry.name))
    : [];
  for (const folder of [join(repository, "themes/default"), stubborn, declared, ...samples]) {
    const preview = await start("preview", folder, "--platform", "linux:hyprland");
    const stage = await openStage(browser, preview);
    const name = (await preview.state()).desktops[0].title;
    const pages = async () => {
      const { frames } = (await preview.state()).desktops[0];
      const found = [];
      for (const { id, surface, url } of frames) {
        const page = await browser.frame(new URL(url).pathname + `?frame=${id}`);
        await page.until(`document.readyState === "complete"`);
        found.push([surface, page]);
      }
      return found;
    };
    // It starts with what this browser says of its own user, and Windows Server asks for
    // less motion. Then each control in turn, as the stage has all of them in one request.
    const asked = await stage.evaluate(`matchMedia("(prefers-reduced-motion: reduce)").matches`);
    await waitFor("the settings of the browser", async () => (await preview.state()).needs.motion === asked);
    const want = async (id, on) => {
      await stage.until(`document.querySelector("#${id}").checked === ${(await preview.state()).needs[id]}`);
      await stage.evaluate(`(() => { const e = document.querySelector("#${id}"); if (e.checked !== ${on}) e.click(); })()`);
      await waitFor(id, async () => (await preview.state()).needs[id] === on);
      await stage.until(`document.querySelector("#${id}").checked === ${on}`);
    };
    await want("motion", false);
    const before = new Map();
    for (const [surface, page] of await pages()) {
      if (folder === stubborn) await page.until(`document.getAnimations().some((it) => it.animationName === "pulse")`);
      before.set(surface, await page.evaluate(LOOK));
    }

    // Without loading again: less motion and more contrast.
    for (const id of ["motion", "contrast"]) await want(id, true);
    await sleep(500);
    for (const [surface, page] of await pages()) {
      const seen = await page.evaluate(LOOK);
      assert.equal(seen.duration, "0ms", `${surface} of ${name}`);
      assert.deepEqual(seen.moving, [], `nothing moves in ${surface} of ${name}`);
      await page.evaluate(axe);
      const { violations, passes, unclear } = await page.evaluate(`axe.run(document, { runOnly: ["color-contrast", "color-contrast-enhanced"] }).then(({ violations, passes, incomplete }) => ({
        violations: violations.flatMap(({ id, nodes }) => nodes.map(({ html, failureSummary }) => id + ": " + html.slice(0, 160) + " " + failureSummary)),
        passes: passes.flatMap(({ nodes }) => nodes).length,
        unclear: incomplete.flatMap(({ nodes }) => nodes).length,
      }))`);
      console.log(`${name}, ${surface}: ${passes} texts with enough contrast, ${unclear} on a gradient or nothing`);
      assert.deepEqual(violations, [], `${surface} of ${name}`);
    }

    // Text of twice the size, in windows that have grown with it.
    await stage.evaluate(`(() => { const e = document.querySelector("#text"); e.value = "200"; e.dispatchEvent(new Event("change")); })()`);
    await waitFor("the size of text", async () => (await preview.state()).needs.text === 200);
    for (const [surface, page] of await pages()) {
      await sleep(300);
      const seen = await page.evaluate(LOOK);
      const usual = before.get(surface);
      // What the theme's own rules say is 10 and 9 px; the token's size is 13.
      if (name.startsWith("stubborn")) assert.equal(seen.size, 26);
      else if (usual.size) assert.equal(seen.size, 2 * usual.size, `${surface} of ${name}`);
      assert.deepEqual(seen.cut.filter((what) => !usual.cut.includes(what)), [], `nothing is cut off in ${surface} of ${name}`);
      console.log(`${name}, ${surface}: base text ${usual.size || "(none)"} px, then ${seen.size} px`);
    }
    await stage.close();
    await preview.stop();
  }
}

async function crashes(browser) {
  step("a renderer that dies and one that hangs are replaced, and safe mode ends it");
  const preview = await start("preview", theme("broken", ["panel"], {}));
  const stage = await openStage(browser, preview);
  const frameNow = async () => (await preview.state()).desktops[0].frames.find((frame) => frame.surface === "panel");
  for (let crash = 1; crash <= 5; crash += 1) {
    const { id } = await waitFor("the panel", async () => {
      const frame = await frameNow();
      return !frame.closed && frame;
    });
    const page = await browser.frame(`panel.html?frame=${id}`);
    await page.until(`document.readyState === "complete"`);
    console.log(`${new Date().toISOString()} frame ${id}: ${crash === 1 ? "its renderer dies" : "it hangs"}`);
    if (crash === 1) void page.crash();
    else void page.evaluate("for (;;);").catch(() => {});
    await waitFor(`crash ${crash}`, async () => (await preview.state()).notes.length === crash, 60);
    assert.equal(await stage.evaluate("1 + 1"), 2, "the stage lives");
  }
  const { notes, desktops } = await preview.state();
  console.log(notes.join("\n"));
  assert.equal(desktops[0].safeMode, true);
  const standin = await browser.frame("/dist/panel/index.html");
  await standin.until(`document.body.innerText.includes("30 %")`);
  await stage.until(`document.querySelector("figcaption").innerText.includes("safe mode")`);
  await sleep(3000);
  assert.equal((await preview.state()).notes.length, 5, "nothing is restarted any more");
  await stage.close();
  await preview.stop();
}

const browser = await launch();
try {
  await sample(browser);
  await edits(browser);
  await needs(browser);
  await hostile(browser);
  await crashes(browser);
  console.log("\nPASS: the preview shows themes and holds them");
} finally {
  await browser.close();
  rmSync(work, { recursive: true, force: true });
}
