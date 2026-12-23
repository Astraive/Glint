# Feasibility spike reports

Each spike under `spikes/` writes its findings here, as the
[decision outputs](../../plan/08-research/feasibility-spikes.md#decision-outputs)
section asks: environment, exact library versions, code revision, evidence,
pass/fail, blockers and a recommendation. Spike code is throwaway and is never
imported by product code.

| Report | Ticket | Status |
|---|---|---|
| [Windows appbar + WebView2 host](windows-appbar.md) | SPK-001 | Code spike passes its self-checks; visual verification pending in SPK-002 |
| [Package security](package-security.md) | SPK-007 | 91 hostile fixtures rejected with no writes; limits and `zip` crate gaps recorded for PKG-001 |
| [Windows audio, network and battery providers](windows-system-providers.md) | SPK-010 | Pass on one Windows 11 laptop: every provider and sub-capability mapped; restart, stale-subscription and COM apartment results recorded; no-battery, device removal and real network changes not verifiable here |
| [WebView2 rendering baseline](webview2-baseline.md) | SPK-008 | One React panel measured in WebView2 157 (fonts, layout, 49 CSS probes, frame timing, images, UIA tree, memory); proposed portable baseline + fallback CSS, WebKitGTK/WKWebView rows UNVERIFIED until SPK-009 |
| [Linux layer-shell + WebKitGTK panel](linux-layer-shell.md) | SPK-003 | Builds and runs in a hosted headless Sway; a running panel loses its content on a scale change; **every hardware row pending** in SPK-004 |
| [macOS window + WKWebView + wallpaper](macos-overlay.md) | SPK-005 | Builds and runs on a hosted virtual Mac; **every hardware row pending** in SPK-006 |
| [Registry discovery and acquisition](registry-performance.md) | SPK-011 | 1k/10k synthetic comparison measured on hosted Linux and Windows 11 machines; strategy chosen in [ADR 0018](../../adr/0018-registry-index-and-prebuilt-artifact.md); network delivery not measured |
