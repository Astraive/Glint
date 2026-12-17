import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createGlintClient, type GlintClient } from "../src/index.ts";
import { GlintProvider, useGlint } from "@glint/sdk/react";

test("useGlint requires a provided client rather than inventing a transport", () => {
  function ReadClient() {
    useGlint();
    return null;
  }

  assert.throws(
    () => renderToStaticMarkup(createElement(ReadClient)),
    /useGlint must be used within a GlintProvider/,
  );
});

test("providers are isolated per tree and rendering cannot cause bridge requests", () => {
  let requests = 0;
  const bridge = {
    request: async () => {
      requests++;
      throw new Error("render must not request");
    },
  };
  const first = createGlintClient(bridge);
  const second = createGlintClient(bridge);

  function ExpectClient({ expected, label }: { expected: GlintClient; label: string }) {
    assert.equal(useGlint(), expected);
    return createElement("span", null, label);
  }

  const tree = createElement(
    GlintProvider,
    { client: first },
    createElement(ExpectClient, { expected: first, label: "first" }),
    createElement(
      GlintProvider,
      { client: second },
      createElement(ExpectClient, { expected: second, label: "nested" }),
    ),
    createElement(ExpectClient, { expected: first, label: "first again" }),
  );
  assert.equal(
    renderToStaticMarkup(tree),
    "<span>first</span><span>nested</span><span>first again</span>",
  );
  assert.equal(
    renderToStaticMarkup(
      createElement(
        GlintProvider,
        { client: second },
        createElement(ExpectClient, { expected: second, label: "separate" }),
      ),
    ),
    "<span>separate</span>",
  );
  assert.equal(requests, 0);
});
