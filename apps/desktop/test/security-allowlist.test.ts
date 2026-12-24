// MGR-012, the page's side: it calls exactly the commands the capability file
// allows, a refused call is a typed problem and a log line, and nothing in the
// sources could render theme content or open a page. The native side is
// tried in src-tauri/tests/security_allowlist.rs and e2e/window.mjs.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it, vi } from "vitest";
import { COMMAND_REFUSED, COMMANDS, commandBridge, FILE_NAME_HEADER, type FileEvent, type Invoke } from "../src/ipc.ts";

const APP = fileURLToPath(new URL("..", import.meta.url));

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? sources(path) : /\.tsx?$/.test(name) ? [path] : [];
  });
}

/** Call everything the bridge can do; returns the commands in order. */
async function callAll(invoke: Invoke): Promise<string[]> {
  const calls: string[] = [];
  const bridge = commandBridge(
    (command, args, options) => {
      calls.push(command);
      return invoke(command, args, options);
    },
    () => "channel",
  );
  await bridge.status();
  await bridge.ping();
  bridge.watchFiles(() => {});
  await bridge.offerFile("a.glint", new Uint8Array());
  await bridge.forgetFile(0);
  await bridge.themes();
  await bridge.review({ offer: 0 });
  await bridge.importTheme(0, "d");
  await bridge.activateTheme("d");
  await bridge.pinTheme("d", true);
  await bridge.removeTheme("d", false);
  await bridge.exportTheme("d");
  await bridge.revertTheme();
  await bridge.lookForUpdate("d");
  await bridge.updateTheme("d", null, null);
  await bridge.safeMode();
  await bridge.recover();
  await bridge.profiles();
  await bridge.createProfile("work", "d");
  await bridge.setSurface("work", "dock", null);
  await bridge.activateProfile("work");
  await bridge.inspectProfile("work");
  await bridge.saveProfile(1, { schemaVersion: 1, id: "work", name: "Work" });
  await bridge.discover("cached");
  await bridge.discoverPreview("official", "a.b", "1.0.0");
  await bridge.discoverGet("official", "a.b", "1.0.0");
  await bridge.lookAtSource("https://example.org/a.glint");
  await bridge.getSource("https://example.org/a.glint");
  await bridge.addRegistry("friend", "https://github.com/friend/themes.git");
  await bridge.stopCore();
  await bridge.systemReport();
  await bridge.saveReport();
  await bridge.openPreview(["d"], "windows");
  await bridge.previewState();
  await bridge.togglePreview("launcher");
  await bridge.placePreview(null);
  await bridge.focusPreview();
  await bridge.closePreview();
  return calls;
}

afterEach(() => vi.restoreAllMocks());

describe("command allow-list", () => {
  it("is the capability file, the page's list and what the bridge calls", async () => {
    const capability = JSON.parse(readFileSync(join(APP, "src-tauri/capabilities/main.json"), "utf8"));
    expect(capability.permissions).toEqual(COMMANDS.map((command) => `allow-${command.replaceAll("_", "-")}`));
    expect(await callAll(async () => null)).toEqual([...COMMANDS]);
  });

  it("turns a refusal into a typed problem and a log line", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    // Tauri's own texts, from a debug and a release build.
    for (const text of ["theme_use not allowed. Command not found", "Command theme_use not allowed by ACL"]) {
      const bridge = commandBridge(
        () => Promise.reject(text),
        () => null,
      );
      const answer = await bridge.activateTheme("d");
      expect(answer).toMatchObject({ ok: false, problem: { code: COMMAND_REFUSED, category: "permission-denied" } });
      expect(log).toHaveBeenLastCalledWith(`glint-desktop: ${COMMAND_REFUSED}: refused the command theme_use`);
    }
  });

  it("passes on a problem of the core as it is", async () => {
    const problem = { code: "GLINT_INSTALL_PINNED", category: "failure", message: "pinned" };
    const bridge = commandBridge(
      () => Promise.reject(problem),
      () => null,
    );
    expect(await bridge.removeTheme("d", true)).toEqual({ ok: false, problem });
  });

  it("sends a chosen file by content, with a plain name", async () => {
    const invoke = vi.fn<Invoke>(async () => ({ id: 1, name: "x" }));
    const bridge = commandBridge(invoke, () => null);
    const content = new Uint8Array([1, 2]);
    await bridge.offerFile("mitternacht-ü\n.glint", content);
    expect(invoke).toHaveBeenCalledWith("offer_file", content, { headers: { [FILE_NAME_HEADER]: "mitternacht---.glint" } });
  });

  it("loses no file between two listeners", () => {
    let send: (event: FileEvent) => void = () => {};
    const bridge = commandBridge(
      async () => null,
      (onEvent) => {
        send = onEvent;
        return null;
      },
    );
    const heard: string[] = [];
    const stop = bridge.watchFiles((event) => heard.push(`first ${event.kind}`));
    send({ kind: "over" });
    stop();
    send({ kind: "left" });
    bridge.watchFiles((event) => heard.push(`second ${event.kind}`));
    expect(heard).toEqual(["first over", "second left"]);
  });
});

describe("the page's sources", () => {
  it("can neither render theme content nor open a page", () => {
    const files = sources(join(APP, "src"));
    expect(files.length).toBeGreaterThan(8);
    for (const file of files) {
      const text = readFileSync(file, "utf8");
      expect(text, file).not.toMatch(/dangerouslySetInnerHTML|innerHTML|<iframe|<object|<embed|<webview|window\.open|target="_blank"|\bhref=|\beval\(/);
    }
  });
});
