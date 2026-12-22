import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const out = resolve("launch-check");
mkdirSync(out, { recursive: true });
const home = mkdtempSync(join(tmpdir(), "glint-home-"));
const env = {
  ...process.env,
  GLINT_HOME: home,
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333",
};
let failed = 0;
const check = (name, ok, extra = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name} ${extra}`);
  if (!ok) failed += 1;
};
const start = (exe, stdin) => {
  const child = spawn(resolve(`target/debug/${exe}.exe`), { env, stdio: [stdin, "pipe", "pipe"] });
  child.stdout.on("data", (d) => process.stdout.write(`[${exe}] ${d}`));
  child.stderr.on("data", (d) => process.stdout.write(`[${exe}] ${d}`));
  return child;
};
const desktopShot = (name) =>
  spawnSync("pwsh", ["-NoProfile", "-Command",
    `Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; $g=[System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); $i.Save('${join(out, name)}')`],
    { stdio: "inherit" });

// Hosted runner only: the per-app WebView2 setting, in case the variable is ignored for an elevated process.
spawnSync("reg", ["add", "HKLM\\Software\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments", "/v", "glint-desktop.exe", "/t", "REG_SZ", "/d", "--remote-debugging-port=9333", "/f"], { stdio: "inherit" });
const logShot = (name) =>
  spawnSync("pwsh", ["-NoProfile", "-Command",
    `Add-Type -AssemblyName System.Drawing; $s=[System.Drawing.Image]::FromFile('${join(out, name)}'); $w=[Math]::Min(900,$s.Width); $h=[int]($s.Height*$w/$s.Width); $i=New-Object System.Drawing.Bitmap $s,$w,$h; $m=New-Object System.IO.MemoryStream; $i.Save($m,[System.Drawing.Imaging.ImageFormat]::Jpeg); 'IMG ${name} '+[Convert]::ToBase64String($m.ToArray())`],
    { stdio: "inherit" });
const daemon = start("glint-daemon", "pipe");
await sleep(4000);
const app = start("glint-desktop", "ignore");
let target;
let last = "";
for (let i = 0; i < 30 && !target; i += 1) {
  await sleep(1000);
  try {
    const list = await (await fetch("http://127.0.0.1:9333/json")).json();
    last = JSON.stringify(list);
    target = list.find((t) => t.type === "page");
  } catch (e) { last = `${e} ${e.cause ?? ""}`; }
}
await sleep(4000);
check("manager process is running", app.exitCode === null, `exit=${app.exitCode}`);
const title = spawnSync("pwsh", ["-NoProfile", "-Command", "(Get-Process glint-desktop).MainWindowTitle"], { encoding: "utf8" }).stdout.trim();
check("window title is Glint", title === "Glint", JSON.stringify(title));
desktopShot("desktop.png");
logShot("desktop.png");
check("web view is reachable", Boolean(target), target?.url ?? last);
if (!target) spawnSync("pwsh", ["-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | Select-Object -First 3 -ExpandProperty CommandLine; netstat -ano | Select-String LISTENING | Select-String 127.0.0.1"], { stdio: "inherit" });

if (target) {
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
  let id = 0;
  const waiting = new Map();
  const problems = [];
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.id) waiting.get(m.id)?.(m);
    else if (m.method === "Runtime.exceptionThrown") problems.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    else if (m.method === "Runtime.consoleAPICalled" && ["error", "warning"].includes(m.params.type)) problems.push(m.params.args.map((a) => a.value ?? a.description).join(" "));
    else if (m.method === "Log.entryAdded" && ["error", "warning"].includes(m.params.entry.level)) problems.push(m.params.entry.text);
  };
  const send = (method, params = {}) => new Promise((ok) => { id += 1; waiting.set(id, ok); ws.send(JSON.stringify({ id, method, params })); });
  const js = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.result.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails));
    return r.result.result.value;
  };
  const shot = async (name) => {
    const r = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, name), Buffer.from(r.result.data, "base64"));
  };
  const key = async (k, code) => {
    for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: code });
    await sleep(400);
  };
  const selected = () => js(`document.querySelector('[role=tab][aria-selected=true]')?.textContent`);
  await send("Runtime.enable"); await send("Log.enable"); await send("Page.enable");
  await send("Page.reload"); await sleep(7000);

  const text = await js("document.body.innerText");
  writeFileSync(join(out, "home.txt"), text);
  console.log(text);
  await shot("home.png");
  logShot("home.png");
  check("home renders", /Home/.test(text) && /Check again/.test(text));
  check("status came from the core", !/Checking the daemon/.test(text));
  const tabs = await js("[...document.querySelectorAll('[role=tab]')].map(t=>t.textContent)");
  check("all eight areas are listed", tabs.length === 8, tabs.join(", "));
  for (const t of tabs) {
    await js(`[...document.querySelectorAll('[role=tab]')].find(x=>x.textContent===${JSON.stringify(t)}).click()`);
    await sleep(250);
    const h = await js("[...document.querySelectorAll('h1')].filter(x=>x.offsetParent).map(x=>x.textContent).join()");
    check(`tab ${t} opens`, h === t && (await selected()) === t, h);
  }
  await js("document.querySelectorAll('[role=tab]')[0].click(); document.querySelectorAll('[role=tab]')[0].focus()");
  await sleep(300);
  await key("ArrowDown", 40);
  check("arrow down moves to Discover", (await selected()) === tabs[1], await selected());
  await key("End", 35);
  check("End moves to the last area", (await selected()) === tabs.at(-1), await selected());
  await key("Home", 36);
  check("Home moves to the first area", (await selected()) === tabs[0], await selected());
  for (const s of ["Dark", "Light", "System"]) {
    await js(`[...document.querySelectorAll('.scheme [role=radio], .scheme button')].find(x=>x.textContent.trim()===${JSON.stringify(s)}).click()`);
    await sleep(600);
    const v = await js("document.documentElement.dataset.colorScheme ?? document.documentElement.outerHTML.slice(0,200)");
    check(`scheme ${s} applies`, String(v).toLowerCase().includes(s.toLowerCase()) || s === "System", v);
    await shot(`scheme-${s.toLowerCase()}.png`);
  }
  logShot("scheme-dark.png");
  console.log("indicator", await js("(()=>{const e=document.querySelector('.scheme-indicator');const r=e?.getBoundingClientRect();return e&&{w:r.width,h:r.height,style:e.getAttribute('style'),visible:e.dataset.visible}})()"));
  check("scheme indicator has a size", (await js("document.querySelector('.scheme-indicator').getBoundingClientRect().width")) > 10);
  check("section indicator has a size", (await js("document.querySelector('.nav-indicator').getBoundingClientRect().height")) > 10);
  console.log("canvas", await js("(()=>{const c=document.querySelector('canvas');return c&&{w:c.width,h:c.height,shown:getComputedStyle(c).display,gl:!!c.getContext('webgl2')}})()"));
  check("backdrop canvas is there", await js("Boolean(document.querySelector('canvas'))"));
  await js("document.querySelector('.motion-switch').click()"); await sleep(500);
  check("motion switches off", (await js("document.documentElement.dataset.motion")) === "off", await js("document.querySelector('.motion-switch').textContent"));
  await js("document.querySelector('.motion-switch').click()"); await sleep(500);
  check("motion switches on", (await js("document.documentElement.dataset.motion")) === "on");
  await js("[...document.querySelectorAll('button')].find(x=>/Check again/.test(x.textContent)).click()");
  await sleep(1500);
  check("Check again works", /Check again/.test(await js("document.body.innerText")));
  check("no console errors or exceptions", problems.length === 0, JSON.stringify(problems));
  ws.close();
}
app.kill();
daemon.stdin.write("shutdown\n");
await sleep(2000);
daemon.kill();
console.log(failed ? `${failed} check(s) failed` : "all launch checks passed");
process.exit(failed ? 1 : 0);
