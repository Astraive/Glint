// SRF-006: execute the Rust surface corpus, keeping its original number lexemes.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { validateThemeManifest, validateThemeManifestWithSurfaces } from "../src/index.ts";
import { parseStrictJson, toPlain, type JsonValue } from "../src/strict-json.ts";
import { parseSurfaceDefinition, SurfaceRejection } from "../src/surfaces.ts";

const fixture = (name: string): string =>
  readFileSync(new URL(`../../../tests/package-fixtures/${name}`, import.meta.url), "utf8");

function field(obj: JsonValue, key: string): JsonValue {
  assert.equal(obj.type, "object", key);
  const value = obj.entries.get(key);
  assert.ok(value !== undefined, key);
  return value;
}

function string(value: JsonValue): string {
  assert.equal(value.type, "string");
  return value.value;
}

function assertSubset(expected: unknown, actual: unknown, pointer: string): void {
  if (expected !== null && typeof expected === "object" && !Array.isArray(expected)) {
    assert.ok(actual !== null && typeof actual === "object" && !Array.isArray(actual), pointer);
    for (const [key, value] of Object.entries(expected)) {
      assert.ok(Object.hasOwn(actual, key), `${pointer}/${key}`);
      assertSubset(value, (actual as Record<string, unknown>)[key], `${pointer}/${key}`);
    }
  } else {
    assert.deepEqual(actual, expected, pointer);
  }
}

const cases = parseStrictJson(fixture("surfaces/cases.json"));
for (const group of ["valid", "invalid"] as const) {
  const entries = field(cases, group);
  assert.equal(entries.type, "array");
  assert.ok(entries.items.length > 0);
  for (const item of entries.items) {
    const name = string(field(item, "name"));
    const id = string(field(item, "id"));
    const surface = field(item, "surface");
    test(`surface corpus ${group}: ${name}`, () => {
      if (group === "valid") {
        const actual = parseSurfaceDefinition(id, surface);
        assert.equal(actual.id, id);
        assertSubset(toPlain(field(item, "expect")), actual, name);
      } else {
        assert.throws(
          () => parseSurfaceDefinition(id, surface),
          (error: unknown) => {
            assert.ok(error instanceof SurfaceRejection);
            assert.equal(error.diagnostic.code, string(field(item, "code")));
            assert.equal(error.diagnostic.pointer, string(field(item, "pointer")));
            assert.notEqual(error.diagnostic.message, "");
            return true;
          },
        );
      }
    });
  }
}

function withSurfaces(surfaces: string): string {
  const minimal = fixture("manifests/valid/minimal.json").trimEnd();
  return (
    minimal.slice(0, -1) +
    ', "renderer": {"kind":"glint-web", "entrypointVersion":1}, "surfaces":' +
    surfaces +
    "}"
  );
}

test("content-only preflight preserves the manifest and warnings, and sorts resolved definitions", () => {
  const text = fixture("manifests/valid/surface-behavior.json").replace(
    '"name": "Glint Test Fixtures"',
    '"name": "Glint Test Fixtures", "extra": "fixture note"',
  );
  const result = validateThemeManifestWithSurfaces(text);
  assert.ok(result.ok);
  const { surfaces, ...manifestResult } = result;
  assert.deepEqual(manifestResult, validateThemeManifest(text));
  assert.equal(result.warnings.length, 1);
  assert.deepEqual(
    surfaces.map(({ id }) => id),
    ["launcher", "panel"],
  );
  assert.equal(surfaces[1]?.placement.height, 44);
  assert.deepEqual(surfaces[1]?.capabilities.required, ["surface.panel"]);
});

test("preflight accepts the minimal theme with no surfaces", () => {
  const result = validateThemeManifestWithSurfaces(fixture("manifests/valid/minimal.json"));
  assert.ok(result.ok);
  assert.deepEqual(result.surfaces, []);
});

test("schema-only validation still accepts opaque placement; preflight rejects it", () => {
  const text = fixture("manifests/valid/full-programmable.json");
  assert.ok(validateThemeManifest(text).ok);
  const result = validateThemeManifestWithSurfaces(text);
  assert.ok(!result.ok);
  assert.deepEqual(
    [result.error.code, result.error.pointer],
    ["GLINT_SURFACE_UNKNOWN_FIELD", "/surfaces/launcher/placement/position"],
  );
});

test("all schema errors precede surface semantics, regardless of surface key order", () => {
  const text = withSurfaces('{"launcher":{"entry":"a.html","placement":{"width":0}},"panel":{}}');
  const base = validateThemeManifest(text);
  assert.ok(!base.ok);
  assert.deepEqual(
    [base.error.code, base.error.pointer],
    ["GLINT_MANIFEST_MISSING_FIELD", "/surfaces/panel/entry"],
  );
  assert.deepEqual(validateThemeManifestWithSurfaces(text), base);
});

test("preflight reports the first surface failure and does not turn an integral float into an integer", () => {
  const text = withSurfaces(
    '{"panel":{"entry":"a.html","placement":{"height":0}},' +
      '"launcher":{"entry":"a.html","placement":{"width":640.0}}}',
  );
  const result = validateThemeManifestWithSurfaces(text);
  assert.ok(!result.ok);
  assert.deepEqual(
    [result.error.code, result.error.pointer],
    ["GLINT_SURFACE_INVALID_TYPE", "/surfaces/launcher/placement/width"],
  );
});

const variantCases = JSON.parse(fixture("surfaces/variants.json")) as {
  surfaces: string;
  valid: { name: string; variants: string }[];
  invalid: { name: string; variants: string; code: string; pointer: string }[];
};
const withVariants = (variants: string): string =>
  `${fixture("manifests/valid/minimal.json").trim().slice(0, -1)},
    "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
    "surfaces": ${variantCases.surfaces}, "variants": ${variants} }`;

for (const { name, variants } of variantCases.valid) {
  test(`variant placement valid: ${name}`, () => {
    const result = validateThemeManifestWithSurfaces(withVariants(variants));
    assert.ok(result.ok, JSON.stringify(result));
    assert.equal(result.surfaces[1]!.placement.height, 44, "the definitions stay the theme's own");
  });
}
for (const { name, variants, code, pointer } of variantCases.invalid) {
  test(`variant placement invalid: ${name}`, () => {
    const result = validateThemeManifestWithSurfaces(withVariants(variants));
    assert.ok(!result.ok);
    assert.deepEqual([result.error.code, result.error.pointer], [code, pointer]);
  });
}
