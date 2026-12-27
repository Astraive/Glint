// What Glint costs on this computer (PERF-001, PERF-002): how long the core takes to
// start and to change the theme, and for each theme the renderers it has, when its
// panel is painted, and what they use while nobody does anything.
//
//   node tests/performance/measure.mjs <folder with glint and glint-daemon> [theme folder...]
//
// The themes are shown by `glint theme preview` in the Chrome or Edge that
// packages/theme-build/browser.mjs finds (CHROME_BIN names another), because no
// native host shows them yet. The numbers belong to this computer and build and
// are printed with both. There is no target to reach. Only one thing fails: a
// theme that is not asked for anything and still keeps a processor busy.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { appendFileSync, chmodSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { arch, cpus, platform, release, tmpdir, totalmem } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { launch } from "../../packages/theme-build/browser.mjs";

const bin = resolve(process.argv[2] ?? "target/debug");
const repository = fileURLToPath(new URL("../../", import.meta.url));
const themes = process.argv.length > 3 ? process.argv.slice(3) : [join(repository, "themes/default")];
const ROUNDS = 5;
const IDLE_SECONDS = 15;
/** Of one processor. Far above what a still page needs, so a slow computer passes. */
const BUSY_PERCENT = 10;

const work = mkdtempSync(join(tmpdir(), "glint-measure-"));
const lines = [];
const say = (line = "") => {
  lines.push(line);
  console.log(line);
};
const median = (all) => [...all].sort((a, b) => a - b)[Math.floor(all.length / 2)];
const mib = (bytes) => `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
const spread = (all) => `${Math.round(median(all))} ms (${Math.round(Math.min(...all))} to ${Math.round(Math.max(...all))})`;

/** Processor time in seconds and memory of its own in bytes, for each process that is still there. */
function usage(pids) {
  const found = new Map();
  if (platform() === "linux") {
    const ticks = Number(spawnSync("getconf", ["CLK_TCK"], { encoding: "utf8" }).stdout);
    for (const pid of pids) {
      try {
        const fields = readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1].split(" ");
        const rollup = readFileSync(`/proc/${pid}/smaps_rollup`, "utf8");
        const own = [...rollup.matchAll(/^Private_\w+:\s+(\d+) kB/gm)].reduce((all, [, kib]) => all + Number(kib), 0);
        found.set(pid, { seconds: (Number(fields[11]) + Number(fields[12])) / ticks, bytes: own * 1024 });
      } catch (error) {
        if (error.code !== "ENOENT" && error.code !== "ESRCH") throw error;
      }
    }
    return found;
  }
  const script =
    platform() === "win32"
      ? ["powershell", ["-NoProfile", "-Command", `Get-Process -Id ${pids.join(",")} -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id) $($_.TotalProcessorTime.TotalSeconds) $($_.PrivateMemorySize64)" }`]]
      : ["ps", ["-o", "pid=,time=,rss=", "-p", pids.join(",")]];
  for (const line of spawnSync(...script, { encoding: "utf8" }).stdout.trim().split(/\r?\n/)) {
    const [pid, time, memory] = line.trim().split(/\s+/);
    // ps says minutes:seconds and KiB.
    const seconds = time.replace(",", ".").split(":").reduce((all, part) => all * 60 + Number(part), 0);
    found.set(Number(pid), { seconds, bytes: Number(memory) * (platform() === "win32" ? 1 : 1024) });
  }
  return found;
}

/**
 * What processes use while nobody does anything. One that ends or begins meanwhile
 * counts for its memory at the end only.
 */
async function idle(pids) {
  const [first, start] = [usage(await pids()), performance.now()];
  await sleep(IDLE_SECONDS * 1000);
  const last = usage(await pids());
  const passed = (performance.now() - start) / 1000;
  let [seconds, bytes] = [0, 0];
  for (const [pid, now] of last) {
    bytes += now.bytes;
    if (first.has(pid)) seconds += now.seconds - first.get(pid).seconds;
  }
  assert.ok(seconds >= 0, `${seconds} s of processor time`);
  return { percent: (seconds / passed) * 100, bytes };
}

async function core() {
  const env = { ...process.env, GLINT_HOME: join(work, "home") };
  const glint = (...args) => {
    const start = performance.now();
    const run = spawnSync(join(bin, "glint"), [...args, "--json"], { cwd: work, env, encoding: "utf8" });
    assert.equal(run.status, 0, `${args.join(" ")}: ${run.stdout}${run.stderr}`);
    return { ms: performance.now() - start, data: JSON.parse(run.stdout).data };
  };
  const start = async () => {
    const begun = performance.now();
    const child = spawn(join(bin, "glint-daemon"), [], { env, stdio: ["pipe", "pipe", "inherit"] });
    const ms = await new Promise((done, fail) => {
      let log = "";
      child.stdout.on("data", (data) => {
        log += data;
        if (log.includes("ipc listening")) done(performance.now() - begun);
      });
      child.once("exit", (code) => fail(new Error(`the core ended (${code}): ${log}`)));
    });
    return { child, ms };
  };
  const stop = async (child) => {
    const ended = new Promise((done) => child.once("exit", done));
    child.stdin.end("shutdown\n");
    assert.equal(await ended, 0);
  };

  const first = await start();
  await stop(first.child);
  const again = [];
  for (let round = 0; round < ROUNDS; round += 1) {
    const { child, ms } = await start();
    again.push(ms);
    await stop(child);
  }
  const { child } = await start();
  const id = glint("theme", "import", join(repository, "tests/package-fixtures/installable-panel")).data.package.id;
  const asked = [];
  const switched = [];
  for (let round = 0; round < ROUNDS; round += 1) {
    asked.push(glint("theme", "list").ms);
    switched.push(glint("theme", "use", id).ms, glint("theme", "use", "default").ms);
  }
  await sleep(2000);
  const rest = await idle(() => [child.pid]);
  await stop(child);

  say("| Core | |");
  say("|---|---|");
  say(`| First start, with a new home folder, until it answers | ${Math.round(first.ms)} ms |`);
  say(`| Later starts | ${spread(again)} |`);
  say(`| \`glint theme use\` through the running core | ${spread(switched)} |`);
  say(`| \`glint theme list\` for comparison: the command itself | ${spread(asked)} |`);
  say(`| Idle for ${IDLE_SECONDS} s | ${rest.percent.toFixed(2)} % of one processor, ${mib(rest.bytes)} |`);
  say();
}

/** Frames that a page is given in two seconds, and the gaps between them. */
const PACE = `new Promise((done) => {
  const gaps = [];
  let last;
  const tick = (now) => {
    if (last !== undefined) gaps.push(now - last);
    last = now;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  setTimeout(() => { gaps.sort((a, b) => a - b); done({ frames: gaps.length, median: gaps[gaps.length >> 1] ?? null, slow: gaps[Math.floor(gaps.length * 0.95)] ?? null }); }, 2000);
})`;

async function theme(folder) {
  const child = spawn(join(bin, "glint"), ["theme", "preview", folder, "--platform", "linux:hyprland"], { stdio: ["pipe", "pipe", "inherit"] });
  let log = "";
  const url = await new Promise((done, fail) => {
    child.stdout.on("data", (data) => {
      log += data;
      const found = /open\s+(http:\S+)/.exec(log);
      if (found && log.includes("Press Enter")) done(found[1]);
    });
    child.once("exit", (code) => fail(new Error(`glint ended (${code}): ${log}`)));
  });
  const browser = await launch();
  // The engine has some that show nothing, so what a theme adds is the difference.
  const renderers = async () => (await browser.processes()).filter(({ type }) => type === "renderer").map(({ id }) => id);
  const bare = (await renderers()).length;
  const stage = await browser.open(url, { width: 1920, height: 1080 });
  // Each frame gets another number when a stage opens.
  await stage.until(`document.querySelector("iframe")`);
  const state = async () => (await fetch(`${url}state`)).json();
  const desktop = async () => (await state()).desktops[0];
  const pageOf = ({ url: address, id }) => browser.frame(`${new URL(address).pathname}?frame=${id}`);

  const { title, frames } = await desktop();
  const painted = [];
  for (const frame of frames) {
    const page = await pageOf(frame);
    await page.until(`document.readyState === "complete"`);
    if (frame.shown) {
      await page.until(`performance.getEntriesByName("first-contentful-paint").length > 0 || document.body.innerText.trim() === ""`);
      const at = await page.evaluate(`performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? null`);
      if (at !== null) painted.push(`${frame.surface.split(".").at(-1)} ${Math.round(at)} ms`);
    }
  }
  await sleep(2000);
  const count = (await renderers()).length;
  const rest = await idle(renderers);
  const shown = frames.filter((frame) => frame.shown).map(({ surface }) => surface);
  say(`| ${title} | ${frames.length} ${frames.length === 1 ? "surface" : "surfaces"}, ${shown.length} of them open | ${count}, and ${bare} before the preview was opened | ${painted.join(", ")} | ${rest.percent.toFixed(2)} % of one processor, ${mib(rest.bytes)} |`);

  const paces = [];
  const hidden = frames.find((frame) => !frame.shown && frame.surface === "launcher");
  if (hidden) {
    const page = await pageOf(hidden);
    const pace = async () => {
      const { frames: number, median: gap, slow } = await page.evaluate(PACE);
      return number === 0 ? "no frames" : `${number} frames in 2 s, ${gap.toFixed(1)} ms apart, ${slow.toFixed(1)} ms at the 95th percentile`;
    };
    paces.push(`${title}, launcher closed: ${await pace()}`);
    await stage.evaluate(`document.querySelector('[aria-label="Show launcher"]').click()`);
    await stage.until(`document.activeElement?.title === "launcher"`);
    paces.push(`${title}, launcher open: ${await pace()}`);
  }
  const engine = await stage.evaluate("navigator.userAgent.match(/(Edg|Chrome|HeadlessChrome)\\/[\\d.]+/g).join(' ')");
  await stage.close();
  await browser.close();
  const ended = new Promise((done) => child.once("exit", done));
  child.stdin.end("\n");
  await ended;
  return { title, engine, paces, percent: rest.percent };
}

const { ImageOS, ImageVersion } = process.env;
say("## What Glint costs here");
say();
say(`${platform()} ${release()} ${arch()}${ImageOS ? `, runner image ${ImageOS} ${ImageVersion}` : ""}; ${cpus()[0]?.model.trim()}, ${cpus().length} processors, ${mib(totalmem())}. Programs: ${bin.split(/[\\/]/).at(-1)} build.`);
say();
await core();
say("| Theme in the preview | Surfaces | Renderer processes | First paint of its open surfaces | Renderers, idle |");
say("|---|---|---|---|---|");
const seen = [];
for (const folder of themes) seen.push(await theme(resolve(folder)));
say();
say(`Engine: ${seen[0].engine}, headless.`);
for (const pace of seen.flatMap(({ paces }) => paces)) say(`- ${pace}`);
say();
if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${lines.join("\n")}\n`);
// Glint protects an installed theme from changes: on Windows with a rule that denies
// them to everyone (crates/glint-package/src/seal.rs), elsewhere with read-only folders.
if (platform() === "win32") spawnSync("icacls", [work, "/remove:d", "*S-1-1-0", "/T", "/C", "/Q"]);
else
  for (const entry of readdirSync(work, { recursive: true, withFileTypes: true }))
    if (entry.isDirectory()) chmodSync(join(entry.parentPath, entry.name), 0o700);
rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
for (const { title, percent } of seen) {
  assert.ok(percent < BUSY_PERCENT, `${title} keeps ${percent.toFixed(1)} % of a processor busy while nobody does anything`);
}
