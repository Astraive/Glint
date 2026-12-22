// Fails when a package in a pnpm lockfile has a known npm advisory of
// moderate severity or higher (REL-010). Run: pnpm audit:check
// Policy, threshold and exceptions: docs/dependency-policy.md.
//
// Reads the lockfile directly, so nothing is installed first, and asks the npm
// registry's bulk advisory endpoint. Uses only Node built-ins.
//
//   node scripts/check-npm-advisories.mjs [--lockfile <file>]
//        [--exceptions <file>] [--advisories <file>] [--today <YYYY-MM-DD>]
//
// --advisories replays a recorded registry response instead of using the
// network; --today fixes the date. Both exist for the offline tests.
// Exit codes: 0 clean, 1 finding or invalid exception, 2 could not audit.

import { readFileSync } from "node:fs";
import { parseArgs } from "node:util";

const ENDPOINT = "https://registry.npmjs.org/-/npm/v1/security/advisories/bulk";
const FAILING_SEVERITIES = new Set(["moderate", "high", "critical"]);
const REPORTED_ONLY = new Set(["info", "low"]);
const MAX_EXCEPTION_DAYS = 90;
const DAY_MS = 24 * 60 * 60 * 1000;

class AuditError extends Error {}

// `packages:` keys are `name@version`, production and development, direct and
// transitive alike. Returns a map of name to installed versions.
function lockedPackages(text) {
  if (!/^lockfileVersion: '9\.\d+'$/m.test(text)) {
    throw new AuditError("unsupported pnpm lockfile version; this check reads version 9");
  }
  const packages = new Map();
  let inPackages = false;
  for (const line of text.split(/\r?\n/)) {
    if (/^\S/.test(line)) {
      inPackages = line === "packages:";
      continue;
    }
    if (!inPackages || !/^ {2}\S/.test(line)) continue;
    const key = /^ {2}'?((?:@[^/@']+\/)?[^/@']+)@([^'():]+)'?:$/.exec(line);
    if (!key || !parseVersion(key[2])) {
      throw new AuditError(`cannot read lockfile package entry: ${line.trim()}`);
    }
    packages.set(key[1], [...(packages.get(key[1]) ?? []), key[2]]);
  }
  if (packages.size === 0) throw new AuditError("the lockfile lists no packages");
  return packages;
}

function parseVersion(text) {
  const match = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(text);
  if (!match) return undefined;
  return { core: match.slice(1, 4).map(Number), pre: match[4]?.split(".") ?? [] };
}

// SemVer 2.0 precedence.
function compareVersions(a, b) {
  for (let i = 0; i < 3; i += 1) {
    if (a.core[i] !== b.core[i]) return a.core[i] - b.core[i];
  }
  if (a.pre.length === 0 || b.pre.length === 0) return b.pre.length - a.pre.length;
  for (let i = 0; i < Math.max(a.pre.length, b.pre.length); i += 1) {
    const [x, y] = [a.pre[i], b.pre[i]];
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    if (x === y) continue;
    const [xn, yn] = [/^\d+$/.test(x), /^\d+$/.test(y)];
    if (xn && yn) return Number(x) - Number(y);
    if (xn !== yn) return xn ? -1 : 1;
    return x < y ? -1 : 1;
  }
  return 0;
}

const OPERATORS = {
  "<": (order) => order < 0,
  "<=": (order) => order <= 0,
  ">": (order) => order > 0,
  ">=": (order) => order >= 0,
  "=": (order) => order === 0,
};

// Advisory ranges are comparators joined by spaces (and) and `||` (or).
// Anything else fails closed: an unreadable range counts as affected.
function isAffected(version, range) {
  const installed = parseVersion(version);
  return range.split("||").some((alternative) => {
    const comparators = alternative.replace(/([<>=])\s+/g, "$1").split(/[\s,]+/).filter(Boolean);
    // A hyphen range ("1.0.0 - 2.0.0"), which this script does not read.
    if (comparators.includes("-")) return true;
    return comparators.every((comparator) => {
      if (comparator === "*") return true;
      const [, operator, bound] = /^(<=|>=|<|>|=)?(.+)$/.exec(comparator);
      const parsed = parseVersion(bound);
      return !parsed || OPERATORS[operator ?? "="](compareVersions(installed, parsed));
    });
  });
}

async function fetchAdvisories(packages) {
  const response = await fetch(ENDPOINT, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(Object.fromEntries(packages)),
    signal: AbortSignal.timeout(60_000),
  });
  if (!response.ok) throw new AuditError(`the npm registry answered HTTP ${response.status}`);
  return response.json();
}

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch (error) {
    throw new AuditError(`cannot read ${path}: ${error.message}`);
  }
}

// The answer maps package names to lists of advisories; `{}` means none.
function checkAdvisories(answer) {
  const isMap = answer !== null && typeof answer === "object" && !Array.isArray(answer);
  if (!isMap || !Object.values(answer).every(Array.isArray)) {
    throw new AuditError("the answer is not a list of advisories");
  }
  return answer;
}

// Every exception needs package, advisory, reason and an expiry at most
// MAX_EXCEPTION_DAYS away. An expired one fails even when nothing matches it.
function checkExceptions(entries, today) {
  if (!Array.isArray(entries)) throw new AuditError("the exception file must hold a JSON array");
  const problems = [];
  for (const entry of entries) {
    const label = `${entry?.package ?? "?"} ${entry?.advisory ?? "?"}`;
    const expires = Date.parse(`${entry?.expires}T00:00:00Z`);
    if (!["package", "advisory", "reason", "expires"].every((key) => entry?.[key]?.trim?.())) {
      problems.push(`exception ${label}: package, advisory, reason and expires are required`);
    } else if (!/^GHSA(-[a-z0-9]{4}){3}$/.test(entry.advisory)) {
      problems.push(`exception ${label}: advisory must be a GHSA ID`);
    } else if (Number.isNaN(expires) || new Date(expires).toISOString().slice(0, 10) !== entry.expires) {
      problems.push(`exception ${label}: expires must be a YYYY-MM-DD date`);
    } else if (expires < today) {
      problems.push(`exception ${label}: expired on ${entry.expires}; upgrade the package or renew it in review`);
    } else if (expires - today > MAX_EXCEPTION_DAYS * DAY_MS) {
      problems.push(`exception ${label}: expires more than ${MAX_EXCEPTION_DAYS} days from now`);
    }
  }
  return problems;
}

async function main() {
  const { values } = parseArgs({
    options: {
      lockfile: { type: "string", default: "pnpm-lock.yaml" },
      exceptions: { type: "string", default: ".github/npm-advisory-exceptions.json" },
      advisories: { type: "string" },
      today: { type: "string", default: new Date().toISOString().slice(0, 10) },
    },
  });
  const today = Date.parse(`${values.today}T00:00:00Z`);
  if (Number.isNaN(today)) throw new AuditError("--today must be a YYYY-MM-DD date");
  const packages = lockedPackages(readFileSync(values.lockfile, "utf8"));
  const exceptions = readJson(values.exceptions);
  const problems = checkExceptions(exceptions, today);
  const advisories = checkAdvisories(
    values.advisories ? readJson(values.advisories) : await fetchAdvisories(packages),
  );

  for (const [name, versions] of packages) {
    for (const advisory of advisories[name] ?? []) {
      const affected = versions.filter((version) => isAffected(version, advisory.vulnerable_versions));
      if (affected.length === 0) continue;
      const id = String(advisory.url).split("/").pop();
      const finding = `${name}@${affected.join(", ")} ${id} ${advisory.severity}: ${advisory.title} (affected: ${advisory.vulnerable_versions}; ${advisory.url})`;
      const exception = exceptions.find((entry) => entry?.package === name && entry?.advisory === id);
      if (exception) {
        console.log(`EXCEPTED until ${exception.expires}: ${finding}`);
      } else if (REPORTED_ONLY.has(advisory.severity)) {
        console.log(`REPORTED: ${finding}`);
      } else {
        // FAILING_SEVERITIES, and any severity this script does not know.
        const note = FAILING_SEVERITIES.has(advisory.severity) ? "" : " [unknown severity]";
        problems.push(`${finding}${note}`);
      }
    }
  }

  for (const problem of problems) console.error(`FAIL: ${problem}`);
  if (problems.length > 0) {
    console.error(`${problems.length} npm audit problem(s) in ${values.lockfile}. See docs/dependency-policy.md.`);
    return 1;
  }
  const source = values.advisories ? "recorded advisories" : "the npm registry";
  console.log(`PASS: ${packages.size} npm packages in ${values.lockfile} checked against ${source}.`);
  return 0;
}

try {
  process.exitCode = await main();
} catch (error) {
  // Network and input failures are never a pass.
  console.error(`ERROR: npm audit could not run: ${error.message}`);
  process.exitCode = 2;
}
