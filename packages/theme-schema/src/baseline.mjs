// The browser features a theme may use without a warning (SDK-007). What each
// engine does is in data/browser-baseline.json, which is measured, not guessed.
import data from "../data/browser-baseline.json" with { type: "json" };

export const BASELINE = data;

const { webview2, webkitgtk, wkwebview } = data.engines;

/** Blank out comments, and strings too unless a URL is wanted; lines stay. */
function code(text, language) {
  const skipped =
    language === "css"
      ? /\/\*[\s\S]*?\*\/|"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\[\s\S]|[^'\\\n])*'|url\([^)"']*\)/g
      : /\/\*[\s\S]*?\*\/|(?<![:\\])\/\/[^\n]*|"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\[\s\S]|[^'\\\n])*'/g;
  return text.replace(skipped, (match) => match.replace(/[^\n]/g, " "));
}

const quoteRegex = (text) => text.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");

/** How a feature looks in source text. */
function pattern({ kind, match }) {
  const name = quoteRegex(match);
  switch (kind) {
    case "property":
      return new RegExp(`(?<=[{;\\s])${name}(?=\\s*:)`, "g");
    case "function":
      return new RegExp(`(?<![\\w-@])${name}\\(`, "g");
    case "selector":
      return new RegExp(`(?<!:)${name}(?![\\w-])`, "g");
    case "at-rule":
      return new RegExp(`${name}(?![\\w-])`, "g");
    case "member":
      return new RegExp(`\\.${name}(?![\\w$])`, "g");
    default:
      return new RegExp(`(?<![\\w$.])${name}(?![\\w$]|\\s*:)`, "g");
  }
}

function explain({ webview2: measured, portable, note }) {
  if (measured === "supported" && portable !== false) return undefined;
  const webkit = `${webkitgtk.name} and ${wkwebview.name}`;
  const reason =
    measured === "unsupported"
      ? { engines: [webview2.name], text: `${webview2.name} does not support it` }
      : portable === false
        ? { engines: [webkitgtk.name, wkwebview.name], text: `${webkit} do not have it` }
        : {
            engines: [webview2.name, webkitgtk.name, wkwebview.name],
            text: `nobody has measured it in ${webview2.name}, ${webkit}`,
          };
  return note && note !== "Chromium only"
    ? { ...reason, text: `${reason.text}. ${note}` }
    : reason;
}

/** Statements that CSS files of the baseline are made of. */
const AT_RULES = new Set([
  "charset",
  "counter-style",
  "font-face",
  "font-feature-values",
  "import",
  "keyframes",
  "-webkit-keyframes",
  "media",
  "namespace",
  "page",
  "supports",
  ...data.features.flatMap(({ kind, match }) => (kind === "at-rule" ? [match.slice(1)] : [])),
]);

/**
 * Warnings for what a file uses outside the baseline. A warning never stops a
 * build: the feature may be behind `@supports`, or not matter.
 */
export function lintBaseline(text, { file, language }) {
  const source = code(text, language);
  const warnings = [];
  const warn = (index, feature, { engines, text: why }) => {
    const line = source.slice(0, index).split("\n").length;
    warnings.push({
      code: "GLINT_BASELINE",
      file,
      line,
      feature,
      engines,
      message: `${file}:${line}: ${feature} is outside the browser baseline: ${why}`,
    });
  };
  for (const feature of data.features) {
    if (feature.language !== language) continue;
    const why = explain(feature);
    if (!why) continue;
    // One place per file and feature is enough to find it.
    const [first] = source.matchAll(pattern(feature));
    if (first) warn(first.index, feature.id, why);
  }
  if (language === "css") {
    const seen = new Set();
    for (const { index, 1: name } of source.matchAll(/@([a-z-]+)/g)) {
      if (AT_RULES.has(name) || seen.has(name)) continue;
      seen.add(name);
      warn(index, `@${name}`, explain({ webview2: "not-measured" }));
    }
  }
  return warnings.sort((a, b) => a.line - b.line);
}
