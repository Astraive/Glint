# Browser baseline for themes

Which CSS and JavaScript a theme can rely on (SDK-007). Glint shows themes in the
engine of the system: WebView2 on Windows, WebKitGTK on Linux and WKWebView on
macOS. Only WebView2 has been measured, on one Windows 11 computer on
2026-11-23 ([SPK-008](../research/spikes/webview2-baseline.md)). Every other
cell says so.

| Status | Meaning |
|---|---|
| yes | Tried in this engine; it works |
| **no** | Tried or specified as missing: do not depend on it |
| not measured | Nobody has tried it |
| unverified | The engine has not been measured at all. SPK-009 does that on real Linux and macOS computers |

"yes" for WebView2 therefore does not mean that the theme works elsewhere. What
the baseline does not list and every browser had by 2023 (flexbox, grid, custom
properties, ES modules, `async`) can be used.

`glint theme build` warns when a theme uses something outside the baseline and
names the engine. A warning does not stop the build: the feature may be optional
or behind `@supports`.

## Features

| Feature | Language | WebView2 157 | WebKitGTK | WKWebView | Note |
|---|---|---|---|---|---|
| `backdrop-filter` | CSS | yes | unverified | unverified |  |
| `-webkit-backdrop-filter` | CSS | **no** | unverified | unverified |  |
| `filter` | CSS | yes | unverified | unverified |  |
| `box-shadow` | CSS | yes | unverified | unverified |  |
| `text-shadow` | CSS | yes | unverified | unverified |  |
| `mask-image` | CSS | yes | unverified | unverified |  |
| `-webkit-mask-image` | CSS | yes | unverified | unverified |  |
| `clip-path` | CSS | yes | unverified | unverified |  |
| `mix-blend-mode` | CSS | yes | unverified | unverified |  |
| `conic-gradient()` | CSS | yes | unverified | unverified |  |
| `:has()` | CSS | yes | unverified | unverified |  |
| `:is()` | CSS | yes | unverified | unverified |  |
| `:focus-visible` | CSS | yes | unverified | unverified |  |
| `@layer` | CSS | yes | unverified | unverified |  |
| `@property` | CSS | yes | unverified | unverified |  |
| `@scope` | CSS | yes | unverified | unverified |  |
| `@starting-style` | CSS | yes | unverified | unverified |  |
| `@container` | CSS | yes | unverified | unverified |  |
| `color-mix()` | CSS | yes | unverified | unverified |  |
| `light-dark()` | CSS | yes | unverified | unverified |  |
| `oklch()` | CSS | yes | unverified | unverified |  |
| `color()` | CSS | yes | unverified | unverified |  |
| `aspect-ratio` | CSS | yes | unverified | unverified |  |
| `anchor positioning (anchor-name)` | CSS | yes | unverified | unverified |  |
| `anchor positioning (position-anchor)` | CSS | yes | unverified | unverified |  |
| `content-visibility` | CSS | yes | unverified | unverified |  |
| `field-sizing` | CSS | yes | unverified | unverified |  |
| `interpolate-size` | CSS | yes | unverified | unverified |  |
| `text-wrap` | CSS | yes | unverified | unverified |  |
| `font-variation-settings` | CSS | yes | unverified | unverified |  |
| `-webkit-line-clamp` | CSS | yes | unverified | unverified |  |
| `scrollbar-color` | CSS | yes | unverified | unverified |  |
| `scrollbar-gutter` | CSS | yes | unverified | unverified |  |
| `animation-timeline` | CSS | yes | unverified | unverified |  |
| `accent-color` | CSS | yes | unverified | unverified |  |
| `color-scheme` | CSS | yes | unverified | unverified |  |
| `-webkit-app-region` | CSS | yes | **no** | **no** | Chromium only |
| `@function` | CSS | not measured | unverified | unverified |  |
| `@view-transition` | CSS | not measured | unverified | unverified |  |
| `if()` | CSS | not measured | unverified | unverified |  |
| `sibling-index()` | CSS | not measured | unverified | unverified |  |
| `corner-shape` | CSS | not measured | unverified | unverified |  |
| `text-box-trim` | CSS | not measured | unverified | unverified |  |
| `text-box` | CSS | not measured | unverified | unverified |  |
| `reading-flow` | CSS | not measured | unverified | unverified |  |
| `zoom` | CSS | not measured | unverified | unverified |  |
| `:open` | CSS | not measured | unverified | unverified |  |
| `Element.animate()` | JS | yes | unverified | unverified |  |
| `document.startViewTransition()` | JS | yes | unverified | unverified |  |
| `navigator.gpu` | JS | yes | unverified | unverified | Exposed; nothing was drawn with it |
| `performance.memory` | JS | yes | **no** | **no** | Chromium only |
| `performance.measureUserAgentSpecificMemory()` | JS | **no** | unverified | unverified |  |
| `Temporal` | JS | not measured | unverified | unverified |  |
| `EyeDropper` | JS | not measured | unverified | unverified |  |
| `navigator.getBattery()` | JS | not measured | unverified | unverified | Use useBattery of the SDK |
| `documentPictureInPicture` | JS | not measured | unverified | unverified |  |
| `showOpenFilePicker()` | JS | not measured | unverified | unverified |  |
| `showSaveFilePicker()` | JS | not measured | unverified | unverified |  |
| `showDirectoryPicker()` | JS | not measured | unverified | unverified |  |
| `BarcodeDetector` | JS | not measured | unverified | unverified |  |
| `SharedArrayBuffer` | JS | not measured | unverified | unverified |  |

The machine-readable form is
[`browser-baseline.json`](../../packages/theme-schema/data/browser-baseline.json);
a test keeps this table equal to it. To add a row, measure the feature, or enter
it as `not-measured`.

## What no engine may do

- Load code from the network. A packaged theme holds all of its scripts, and the
  [renderer policy](../security/renderer-policy.md) blocks every other address.
- Run native add-ons. They are out of scope for themes.
- Use `eval`, inline scripts, workers or frames: the content security policy
  forbids them in every engine.
