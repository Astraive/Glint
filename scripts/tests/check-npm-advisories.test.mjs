// Offline proof of the npm advisory gate (REL-010): the recorded vulnerable
// lockfile fails with its advisory IDs, the clean one passes and an expired
// exception fails. Run: node --test scripts/tests/check-npm-advisories.test.mjs

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const SCRIPT = fileURLToPath(new URL("../check-npm-advisories.mjs", import.meta.url));
const FIXTURES = fileURLToPath(new URL("../../tests/fixtures/ci/", import.meta.url));
const ADVISORIES = join(FIXTURES, "npm-advisories.json");
const VULNERABLE = join(FIXTURES, "vulnerable-pnpm-lock.yaml");
const CLEAN = join(FIXTURES, "clean-pnpm-lock.yaml");
const IDS = Object.entries(JSON.parse(readFileSync(ADVISORIES, "utf8"))).flatMap(([name, list]) =>
  list.map((advisory) => ({ package: name, advisory: advisory.url.split("/").pop() })),
);

const scratch = mkdtempSync(join(tmpdir(), "glint-npm-advisories-"));
after(() => rmSync(scratch, { recursive: true }));

function file(name, content) {
  const path = join(scratch, name);
  writeFileSync(path, typeof content === "string" ? content : JSON.stringify(content));
  return path;
}

function audit(lockfile, { exceptions = [], advisories = ADVISORIES, today = "2026-12-22" } = {}) {
  const args = ["--lockfile", lockfile, "--advisories", advisories, "--today", today];
  const result = spawnSync(
    process.execPath,
    [SCRIPT, ...args, "--exceptions", file("exceptions.json", exceptions)],
    { encoding: "utf8" },
  );
  return { status: result.status, output: result.stdout + result.stderr };
}

const except = (expires) => IDS.map((id) => ({ ...id, reason: "test", expires }));

test("a vulnerable lockfile fails with every advisory ID, direct and transitive", () => {
  const { status, output } = audit(VULNERABLE);
  assert.equal(status, 1);
  assert.ok(IDS.length > 1);
  for (const { advisory } of IDS) assert.match(output, new RegExp(`FAIL: .*${advisory}`));
  assert.match(output, /FAIL: async@2\.6\.3 GHSA-fwr7-v2mv-hh25 high/);
  assert.match(output, /FAIL: lodash@4\.17\.15 GHSA-/);
});

test("a clean lockfile passes against the same advisories", () => {
  const { status, output } = audit(CLEAN);
  assert.equal(status, 0, output);
  assert.match(output, /PASS: 2 npm packages/);
});

test("an exception holds until its expiry date and fails afterwards", () => {
  const exceptions = except("2027-01-31");
  const current = audit(VULNERABLE, { exceptions });
  assert.equal(current.status, 0, current.output);
  assert.match(current.output, /EXCEPTED until 2027-01-31: lodash/);
  assert.equal(audit(VULNERABLE, { exceptions, today: "2027-01-31" }).status, 0);
  // Expired: fails even though the lockfile has since become clean.
  const expired = audit(CLEAN, { exceptions, today: "2027-02-01" });
  assert.equal(expired.status, 1);
  assert.match(expired.output, /exception lodash GHSA-.*expired on 2027-01-31/);
});

test("an exception covers only its own package and advisory", () => {
  const [excepted, ...others] = except("2027-01-31");
  const { status, output } = audit(VULNERABLE, { exceptions: [excepted] });
  assert.equal(status, 1);
  assert.doesNotMatch(output, new RegExp(`FAIL: .*${excepted.advisory}`));
  for (const { advisory } of others) assert.match(output, new RegExp(`FAIL: .*${advisory}`));
});

test("incomplete, malformed and open-ended exceptions fail", () => {
  const [valid] = except("2027-01-31");
  for (const [change, message] of [
    [{ reason: " " }, /are required/],
    [{ expires: undefined }, /are required/],
    [{ expires: "2027-02-31" }, /must be a YYYY-MM-DD date/],
    [{ expires: "2027-12-22" }, /more than 90 days/],
    [{ advisory: "CVE-2021-23337" }, /must be a GHSA ID/],
  ]) {
    const { status, output } = audit(CLEAN, { exceptions: [{ ...valid, ...change }] });
    assert.equal(status, 1, output);
    assert.match(output, message);
  }
});

test("low severity is reported without failing; an unknown severity fails", () => {
  const advisory = (severity, range = ">=4.0.0 <5.0.0-0 || 1.0.0") =>
    file("severity.json", {
      lodash: [
        {
          url: "https://github.com/advisories/GHSA-aaaa-bbbb-cccc",
          title: "synthetic",
          severity,
          vulnerable_versions: range,
        },
      ],
    });
  const low = audit(CLEAN, { advisories: advisory("low") });
  assert.equal(low.status, 0, low.output);
  assert.match(low.output, /REPORTED: lodash@4\.18\.1 GHSA-aaaa-bbbb-cccc low/);
  assert.equal(audit(CLEAN, { advisories: advisory("severe") }).status, 1);
  // Ranges the script cannot read count as affected.
  for (const range of ["4.0.0 - 5.0.0", "4.x"]) {
    assert.equal(audit(CLEAN, { advisories: advisory("high", range) }).status, 1, range);
  }
});

test("what cannot be audited is an error, never a pass", () => {
  const lock = readFileSync(CLEAN, "utf8");
  for (const [name, text] of [
    ["old.yaml", lock.replace("'9.0'", "'6.0'")],
    ["empty.yaml", "lockfileVersion: '9.0'\n"],
    ["git.yaml", lock.replace("  async@2.6.4:\n", "  async@https://codeload.example/a.tgz:\n")],
  ]) {
    const { status, output } = audit(file(name, text));
    assert.equal(status, 2, `${name}: ${output}`);
  }
  for (const answer of [{ error: "try again later" }, [], null, "ok"]) {
    const { status, output } = audit(CLEAN, { advisories: file("answer.json", JSON.stringify(answer)) });
    assert.equal(status, 2, output);
  }
});
