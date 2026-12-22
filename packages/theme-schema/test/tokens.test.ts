// Golden design token corpus (PKG-009): the same cases and expectations that
// crates/glint-schema/tests/tokens.rs runs through the Rust validator.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  CONTRAST_REQUIREMENTS,
  MAX_TOKENS_BYTES,
  TOKEN_ERROR_CODES,
  validateTokens,
  type TokensFile,
} from "../src/index.ts";

interface Case {
  name: string;
  text?: string;
  edits?: [string, string][];
  values?: Record<string, string>;
  problems?: { code: string; pointer: string }[];
}

interface Corpus {
  errorCodes: string[];
  contrastRequirements: [string, string, number][];
  valid: Case[];
  invalid: Case[];
}

const read = (path: string): string => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
const base = read("tests/package-fixtures/tokens/base.json").replaceAll("\r\n", "\n");
const corpus = JSON.parse(read("tests/package-fixtures/tokens/cases.json")) as Corpus;

function document({ name, text, edits = [] }: Case): string {
  return (
    text ??
    edits.reduce((result, [from, to]) => {
      assert.equal(result.split(from).length, 2, `${name}: ${from} must occur exactly once`);
      return result.split(from).join(to);
    }, base)
  );
}

test("codes and contrast requirements match the corpus (and so the Rust tables)", () => {
  assert.deepEqual([...TOKEN_ERROR_CODES], corpus.errorCodes);
  assert.deepEqual(CONTRAST_REQUIREMENTS, corpus.contrastRequirements);
});

for (const entry of corpus.valid) {
  test(`tokens corpus valid: ${entry.name}`, () => {
    const result = validateTokens(document(entry));
    assert.ok(result.ok, JSON.stringify(result));
    const { colors, values } = result.tokens;
    const accepted: Record<string, string> = { ...(colors.dark ?? colors.light), ...values };
    for (const [token, value] of Object.entries(entry.values ?? {})) {
      assert.equal(accepted[token], value, token);
    }
  });
}

for (const entry of corpus.invalid) {
  test(`tokens corpus invalid: ${entry.name}`, () => {
    const result = validateTokens(document(entry));
    assert.ok(!result.ok, "accepted");
    assert.deepEqual(
      result.problems.map(({ code, pointer }) => ({ code, pointer })),
      entry.problems,
      JSON.stringify(result.problems),
    );
    for (const problem of result.problems) assert.notEqual(problem.message, "");
  });
}

test("the size limit counts UTF-8 bytes", () => {
  const sized = (bytes: number): string => {
    const rest = `{"schemaVersion":1,"extra":""}`.length;
    return `{"schemaVersion":1,"extra":"${"\u00e9".repeat((bytes - rest) / 2)}"}`;
  };
  for (const [bytes, code] of [
    [MAX_TOKENS_BYTES, "GLINT_TOKENS_UNKNOWN_FIELD"],
    [MAX_TOKENS_BYTES + 2, "GLINT_TOKENS_TOO_LARGE"],
  ] as const) {
    const result = validateTokens(sized(bytes));
    assert.ok(!result.ok);
    assert.deepEqual(result.problems.map((problem) => problem.code), [code]);
  }
});

test("the generated types describe the default theme's tokens file", () => {
  const text = read("themes/default/theme/tokens.json");
  const file = JSON.parse(text) as TokensFile;
  const result = validateTokens(text);
  assert.ok(result.ok, JSON.stringify(result));
  assert.equal(result.tokens.colors.light?.["text.primary"], file.colorSchemes.light?.["text.primary"]);
  assert.equal(result.tokens.values["panel.height"], file.tokens["panel.height"]);
  assert.equal(result.tokens.values["font.weight.strong"], String(file.tokens["font.weight.strong"]));
});
