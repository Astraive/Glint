// SDK-006: every exported method has a complete section in API.md, and the
// capability it names is the one the SDK uses. It also writes the examples to
// `.examples/`, where `docs:check` type-checks them.
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import * as sdk from "../src/index.ts";
import * as mock from "../src/mock.ts";
import * as react from "../src/react.ts";

const PARTS = [
  "Input",
  "Output",
  "Capability",
  "Permission",
  "Systems",
  "Errors",
  "Rate",
  "Privacy",
  "Fallback",
];

function methods(value, prefix = "") {
  return Object.entries(value).flatMap(([name, member]) =>
    typeof member === "function" ? [prefix + name] : methods(member, `${prefix}${name}.`),
  );
}

const functions = (module) =>
  Object.entries(module).flatMap(([name, value]) => (typeof value === "function" ? [name] : []));

const exported = [
  ...functions(sdk),
  ...functions(react),
  ...functions(mock),
  ...methods(sdk.createGlintClient(mock.createMockHost().bridge)),
];

/** The capabilities a section must name. */
const needed = {
  "events.snapshot": Object.values(sdk.TOPIC_CAPABILITIES),
  "events.subscribe": Object.values(sdk.TOPIC_CAPABILITIES),
  "system.audio.set": [sdk.WRITE_CAPABILITIES["system.audio.set"]],
  "desktop.workspaces.switchTo": [sdk.WRITE_CAPABILITIES["desktop.workspaces.switch"]],
  "system.brightness.set": [sdk.WRITE_CAPABILITIES["system.brightness.set"]],
  "system.power.sleep": [sdk.WRITE_CAPABILITIES["system.power.sleep"]],
  "system.power.shutDown": [sdk.WRITE_CAPABILITIES["system.power.shutdown"]],
  useBrightness: [
    sdk.TOPIC_CAPABILITIES.brightness,
    sdk.WRITE_CAPABILITIES["system.brightness.set"],
  ],
  useAudio: [sdk.TOPIC_CAPABILITIES.audio, sdk.WRITE_CAPABILITIES["system.audio.set"]],
  useBattery: [sdk.TOPIC_CAPABILITIES.battery],
  useNetwork: [sdk.TOPIC_CAPABILITIES.network],
  useWorkspaces: [
    sdk.TOPIC_CAPABILITIES.workspaces,
    sdk.WRITE_CAPABILITIES["desktop.workspaces.switch"],
  ],
};

/** A section's example as a module; a hook is used inside a component. */
function example(name, code) {
  if (/^import /.test(code)) return `${code}\nexport {};\n`;
  const body = name.startsWith("use")
    ? `export function Example() {\n${code}\n}`
    : `${code}\nexport {};`;
  const hooks = functions(react).filter((hook) => code.includes(`${hook}(`));
  return `import type { GlintClient } from "@glint/sdk";
${hooks.length > 0 ? `import { ${hooks.join(", ")} } from "@glint/sdk/react";\n` : ""}declare const glint: GlintClient;
${body}
`;
}

function problems(text, examples = new Map()) {
  const found = [];
  if (!/^> Pre-release\..*\n(> .*\n)*> .*not published to npm/m.test(text)) {
    found.push("the pre-release notice is missing");
  }
  const sections = new Map();
  for (const part of text.split(/^### /m).slice(1)) {
    const heading = part.slice(0, part.indexOf("\n"));
    const name = /^`([\w.]+)(\(.*\))?`$/.exec(heading)?.[1];
    if (name === undefined || sections.has(name)) found.push(`unexpected heading: ${heading}`);
    else sections.set(name, part.split(/^## /m)[0]);
  }
  for (const name of exported) {
    const section = sections.get(name);
    if (section === undefined) {
      found.push(`${name}: no section`);
      continue;
    }
    for (const label of PARTS) {
      if (!new RegExp(`^- \\*\\*${label}:\\*\\* \\S`, "m").test(section)) {
        found.push(`${name}: no "${label}"`);
      }
    }
    const code = /^```tsx?\n([\s\S]+?)\n```$/m.exec(section)?.[1];
    if (code === undefined) found.push(`${name}: no example`);
    else examples.set(name, example(name, code));
    const capability = /^- \*\*Capability:\*\* (.*)$/m.exec(section)?.[1] ?? "";
    for (const id of needed[name] ?? []) {
      if (id !== null && !capability.includes(`\`${id}\``)) {
        found.push(`${name}: the capability ${id} is not named`);
      }
    }
  }
  for (const name of sections.keys()) {
    if (!exported.includes(name)) found.push(`${name}: documented but not exported`);
  }
  return found;
}

const text = readFileSync(new URL("../API.md", import.meta.url), "utf8");
const examples = new Map();
const found = problems(text, examples);
// The check itself: a removed part, section or notice must be reported.
for (const [what, broken] of [
  ["a part", text.replace(/^- \*\*Privacy:.*\n/m, "")],
  ["a section", text.replace("### `system.audio.set(", "### `system.audio.change(")],
  ["the notice", text.replace("Pre-release.", "Stable.")],
  ["a capability", text.replaceAll("system.battery.read", "system.battery.level")],
]) {
  if (problems(broken).length === 0) found.push(`the check does not notice ${what}`);
}
for (const problem of found) console.error(`API.md: ${problem}`);
if (found.length > 0) process.exitCode = 1;
else console.log(`API.md covers all ${exported.length} exported methods.`);

const folder = new URL("../.examples/", import.meta.url);
rmSync(folder, { recursive: true, force: true });
mkdirSync(folder);
for (const [name, code] of examples) writeFileSync(new URL(`${name}.tsx`, folder), code);
