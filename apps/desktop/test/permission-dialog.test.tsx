// The review before a theme is installed or used (MGR-004): publisher, source,
// every permission with its reason, supported systems, signature and how to
// revoke, and no word that claims a check which did not happen.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { questionTexts, ReviewDetails } from "../src/installed/QuestionDialog.tsx";
import type { ThemeReview } from "../src/ipc.ts";
import { MIDNIGHT, themeOf } from "./fake-bridge.ts";

const render = (change: Partial<ThemeReview> = {}) => renderToStaticMarkup(<ReviewDetails review={{ ...MIDNIGHT, ...change }} />);

describe("review", () => {
  it("lists every permission with its reason", () => {
    const html = render();
    for (const { id, reason } of MIDNIGHT.permissions) {
      expect(html).toContain(id);
      expect(html).toContain(reason);
    }
    expect(html).toContain("Required, moderate sensitivity, changes a system setting. Not granted.");
    expect(html).toContain("Optional, low sensitivity. Not granted.");
    expect(html).toContain("How to revoke");
    expect(html).toContain("remove the theme: its permissions go with it");
  });

  it("shows publisher, source, systems and the missing signature plainly", () => {
    const html = render();
    expect(html).toContain("Fixture Author (https://example.org), as the package says. Not verified.");
    expect(html).toContain("Unsigned. Nobody has checked who made this theme or whether it was changed.");
    expect(html).toContain("Local file midnight.glint");
    expect(html).toContain("Windows, Linux");
    expect(html).toContain(MIDNIGHT.digest);
  });

  it("never calls anything verified, least of all something official", () => {
    for (const change of [
      {},
      { signing: "unknown" },
      { id: "official.midnight", name: "Official Midnight", publisher: { name: "Glint" } },
    ] satisfies Partial<ThemeReview>[]) {
      const html = render(change);
      // The only use of the word is to say that nobody did.
      expect(html.replace(/Not verified\./g, "")).not.toMatch(/verified|trusted|authentic/i);
    }
    expect(render({ id: "official.midnight" })).toContain("in a name proves nothing");
    expect(render()).not.toContain("in a name proves nothing");
    expect(render({ signing: "unknown" })).toContain("Glint cannot check signatures yet.");
  });

  it("warns when the system is not supported or lacks something", () => {
    expect(render({ host: "macos" })).toContain("Its author does not support macOS, the system you are on.");
    const html = render({
      capability_notices: [{ id: "system.audio.write", role: "required", status: "blocking", reason: "GLINT_X" }],
    });
    expect(html).toContain("This system does not offer it, so the theme cannot be used here.");
  });

  it("says when there is nothing to grant, and what a grant covers when there is one", () => {
    expect(render({ permissions: [] })).toContain("It asks for none.");
    const [first] = MIDNIGHT.permissions;
    if (first === undefined) throw new Error("no permission");
    const html = render({ permissions: [{ ...first, granted: true }] });
    expect(html).toContain("changes a system setting. Granted.");
    expect(html).toContain("this exact release in the profile default");
  });

  it("shows a package's own words as text only", () => {
    const html = render({ name: "x", description: '<img src=x onerror="alert(1)">', publisher: { name: "<b>Glint</b>" } });
    expect(html).not.toMatch(/<img|<b>/);
  });
});

describe("questions", () => {
  it("asks before installing and before using", () => {
    const offer = { id: 0, name: "midnight.glint" };
    const install = questionTexts({ kind: "install", offer, review: MIDNIGHT });
    expect(install.title).toBe("Install Midnight?");
    expect(install.answers).toEqual([{ text: "Install" }]);
    expect(renderToStaticMarkup(install.details)).toContain("system.audio.write");
    const use = questionTexts({ kind: "use", review: MIDNIGHT });
    expect(use.title).toBe("Use Midnight?");
    expect(renderToStaticMarkup(use.details)).toContain("system.audio.write");
  });

  it("names the profiles that use a theme and offers the default theme", () => {
    const used = questionTexts({ kind: "remove", theme: themeOf(MIDNIGHT, { profiles: ["home", "work"] }) });
    expect(renderToStaticMarkup(used.details)).toContain("<li>home</li><li>work</li>");
    expect(used.description).toContain("gets the default theme");
    expect(used.answers).toEqual([{ text: "Remove anyway", fallback: true }]);
    expect(questionTexts({ kind: "remove", theme: themeOf(MIDNIGHT, { pinned: true }) }).answers).toEqual([]);
    expect(questionTexts({ kind: "remove", theme: themeOf(MIDNIGHT) }).answers).toEqual([{ text: "Remove" }]);
  });
});
