// Drives a headless Chrome or Edge over its debugging port, for tests that have
// to see a theme as an engine shows it. Needs nothing installed beside the browser.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize, sep } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const CANDIDATES = [
  process.env.CHROME_BIN,
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
];

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".json": "application/json",
  ".woff2": "font/woff2",
};

/** What a native host sends with each file: read from the Rust source of truth. */
export function contentSecurityPolicy() {
  const source = readFileSync(
    new URL("../../crates/glint-renderer/src/policy.rs", import.meta.url),
    "utf8",
  );
  const text = /CONTENT_SECURITY_POLICY: &str = "([^"]+)"/.exec(source)?.[1];
  if (!text) throw new Error("no CONTENT_SECURITY_POLICY in glint-renderer");
  return text.replace(/\\\n\s*/g, "");
}

/** Serves a package folder on a local port, with the theme CSP. */
export async function serve(folder) {
  const csp = contentSecurityPolicy();
  const server = createServer((request, response) => {
    if (request.url === "/favicon.ico") {
      // Only a browser window asks for it.
      response.writeHead(204).end();
      return;
    }
    const path = normalize(join(folder, decodeURIComponent(request.url.split("?")[0])));
    const found = path.startsWith(folder + sep) && existsSync(path) && extname(path) !== "";
    response.writeHead(found ? 200 : 404, {
      "content-type": TYPES[extname(path)] ?? "application/octet-stream",
      "content-security-policy": csp,
      "x-content-type-options": "nosniff",
    });
    response.end(found ? readFileSync(path) : undefined);
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    close: () => {
      const closed = new Promise((done) => server.close(done));
      // A browser keeps connections open that it never used.
      server.closeAllConnections();
      return closed;
    },
  };
}

/** The debugging port, which a slow computer may name before it answers. */
async function dial(endpoint) {
  for (let attempt = 1; ; attempt += 1) {
    const socket = new WebSocket(endpoint);
    const open = await new Promise((done) => {
      socket.onopen = () => done(true);
      socket.onerror = () => done(false);
    });
    if (open) return socket;
    if (attempt === 20) throw new Error("the debugging port did not answer");
    await new Promise((done) => setTimeout(done, 250));
  }
}

/**
 * Starts a browser. `open` gives a page; `close` ends everything. A WebView2 has
 * one page and cannot open another: with `onePage` that one is used in turn.
 */
export async function launch({ onePage = false } = {}) {
  const binary = CANDIDATES.find((path) => path && existsSync(path));
  if (!binary) throw new Error("no Chrome or Edge found; name one in CHROME_BIN");
  const profile = mkdtempSync(join(tmpdir(), "glint-browser-"));
  const process_ = spawn(
    binary,
    [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-extensions",
      "--disable-background-networking",
      // Hosted runners have no user namespace for the browser's own sandbox.
      ...(process.env.CI ? ["--no-sandbox"] : []),
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  const endpoint = await new Promise((done, fail) => {
    let log = "";
    process_.stderr.on("data", (chunk) => {
      log += chunk;
      const found = /DevTools listening on (ws:\S+)/.exec(log);
      if (found) done(found[1]);
    });
    process_.once("exit", (code) => fail(new Error(`the browser ended (${code}): ${log}`)));
  });
  const socket = await dial(endpoint).catch((error) => {
    // Left alone it would keep the test program from ending.
    process_.kill();
    throw error;
  });
  let next = 0;
  const answers = new Map();
  const listeners = new Map();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id !== undefined) {
      const { done, fail } = answers.get(message.id);
      answers.delete(message.id);
      if (message.error) fail(new Error(message.error.message));
      else done(message.result);
    } else {
      listeners.get(message.sessionId)?.(message.method, message.params);
    }
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((done, fail) => {
      next += 1;
      answers.set(next, { done, fail });
      socket.send(JSON.stringify({ id: next, method, params, sessionId }));
    });

  async function open(url, { width, height, media = [], timezone, onMessage } = {}) {
    const { targetId } = onePage
      ? (await send("Target.getTargets")).targetInfos.find(({ type }) => type === "page")
      : await send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    const call = (method, params) => send(method, params, sessionId);
    const problems = [];
    const evaluate = async (expression) => {
      const { result, exceptionDetails } = await call("Runtime.evaluate", {
        expression,
        awaitPromise: true,
        returnByValue: true,
      });
      if (exceptionDetails) {
        throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      }
      return result.value;
    };
    const reply = (text) => evaluate(`glintReceive(${JSON.stringify(text)})`).catch(() => {});
    listeners.set(sessionId, (method, params) => {
      if (method === "Runtime.bindingCalled" && params.name === "glintPost") {
        onMessage?.(params.payload, reply);
      } else if (method === "Runtime.exceptionThrown") {
        const { exception, text } = params.exceptionDetails;
        problems.push(exception?.description ?? text);
      } else if (method === "Log.entryAdded" && params.entry.level === "error") {
        problems.push(`${params.entry.text} ${params.entry.url ?? ""}`);
      } else if (method === "Runtime.consoleAPICalled" && params.type === "error") {
        problems.push(params.args.map((arg) => arg.value ?? arg.description).join(" "));
      }
    });
    await call("Page.enable");
    await call("Runtime.enable");
    await call("Log.enable");
    await call("Emulation.setDeviceMetricsOverride", {
      width,
      height,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await call("Emulation.setEmulatedMedia", { features: media });
    if (timezone) await call("Emulation.setTimezoneOverride", { timezoneId: timezone });
    if (onMessage) {
      await call("Runtime.addBinding", { name: "glintPost" });
      // The part that a native host puts on the page before any theme code.
      await call("Page.addScriptToEvaluateOnNewDocument", {
        source: `{
          const port = { onmessage: null, post: (text) => glintPost(text) };
          window.glintHost = port;
          window.glintReceive = (text) => port.onmessage?.(text);
        }`,
      });
    }
    await call("Page.navigate", { url });
    await until(() => evaluate("document.readyState === 'complete' && location.href !== 'about:blank'"));
    return {
      problems,
      evaluate,
      text: () => evaluate("document.body.innerText"),
      // `Boolean`, because an element cannot be handed over.
      until: (expression) => until(() => evaluate(`Boolean(${expression})`), expression),
      /** A real key press, as the window would get it. */
      async key(key, { shift = false, text } = {}) {
        const code = { Tab: 9, Enter: 13, Escape: 27, ArrowUp: 38, ArrowDown: 40, ArrowRight: 39 };
        const event = {
          key,
          code: key,
          windowsVirtualKeyCode: code[key] ?? key.toUpperCase().charCodeAt(0),
          modifiers: shift ? 8 : 0,
          ...(text && { text }),
        };
        await call("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...event });
        await call("Input.dispatchKeyEvent", { type: "keyUp", ...event });
      },
      insert: (text) => call("Input.insertText", { text }),
      /** What the page looks like, as a PNG in base64. */
      screenshot: async () => (await call("Page.captureScreenshot", { format: "png" })).data,
      close: async () => {
        listeners.delete(sessionId);
        if (onePage) {
          await call("Page.navigate", { url: "about:blank" });
          await send("Target.detachFromTarget", { sessionId });
        } else {
          await send("Target.closeTarget", { targetId });
        }
      },
    };
  }

  /** A document in a frame of another origin, which is a target of its own. */
  async function frame(part) {
    let found;
    await until(async () => {
      const { targetInfos } = await send("Target.getTargets");
      found = targetInfos.find(({ type, url }) => type === "iframe" && url.includes(part));
      return found;
    }, `a frame with ${part}`);
    const { sessionId } = await send("Target.attachToTarget", { targetId: found.targetId, flatten: true });
    const call = (method, params) => send(method, params, sessionId);
    const evaluate = async (expression) => {
      const { result, exceptionDetails } = await call("Runtime.evaluate", {
        expression,
        awaitPromise: true,
        returnByValue: true,
        userGesture: true,
      });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    };
    return {
      url: found.url,
      evaluate,
      text: () => evaluate("document.body.innerText"),
      until: (expression) => until(() => evaluate(`Boolean(${expression})`), expression),
      /** Ends the process that shows it, as an engine bug would. */
      crash: () => call("Page.crash").catch(() => {}),
    };
  }

  /** The addresses of everything that is open. */
  const targets = async () => (await send("Target.getTargets")).targetInfos.map(({ type, url }) => `${type} ${url}`);
  /** The browser's processes: `type`, `id` and `cpuTime` in seconds. */
  const processes = async () => (await send("SystemInfo.getProcessInfo")).processInfo;

  return {
    open,
    /** Such as `Edg/157.0.4341.60`. */
    version: async () => (await send("Browser.getVersion")).product,
    frame,
    targets,
    processes,
    async close() {
      const ended = new Promise((done) => process_.once("exit", done));
      if (process.platform === "win32") {
        // A renderer in an endless loop outlives its browser there, so this one
        // ends with the processes it started.
        spawnSync("taskkill", ["/PID", String(process_.pid), "/T", "/F"]);
      } else {
        await send("Browser.close").catch(() => {});
      }
      await ended;
      socket.close();
      try {
        rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
      } catch (error) {
        // Windows keeps files of a process that is just ending.
        console.log(`left behind: ${profile} (${error.code})`);
      }
    },
  };
}

async function until(condition, what = "the page") {
  for (const end = Date.now() + 20_000; Date.now() < end; ) {
    if (await condition().catch(() => false)) return;
    await sleep(25);
  }
  throw new Error(`gave up waiting for ${what}`);
}

/** Connects a page to an SDK bridge such as the mock host's. */
export function connect(bridge) {
  const closers = new Map();
  return (text, reply) => {
    const request = JSON.parse(text);
    const deliver = (message) => reply(JSON.stringify(message));
    if (request.method === "subscription.close") {
      closers.get(request.requestId)?.();
      closers.delete(request.requestId);
    } else if (request.method.endsWith(".subscribe")) {
      void bridge.subscribe(request, deliver).then((port) => {
        closers.set(request.requestId, port.close);
        deliver(port.response);
      });
    } else {
      void bridge.request(request).then(deliver);
    }
  };
}
