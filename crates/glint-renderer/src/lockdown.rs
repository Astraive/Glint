//! Ways out of a page that no CSP covers (RND-009): WebRTC, and connections or
//! lookups an engine makes ahead of time.

/// Response headers that go with every asset, beside the policy.
///
/// - `X-DNS-Prefetch-Control`: the engine looks up no name for a link.
/// - `Permissions-Policy`: features that ask the user or the network are off
///   for the page and everything in it.
pub const RESPONSE_HEADERS: [(&str, &str); 2] = [
    ("X-DNS-Prefetch-Control", "off"),
    (
        "Permissions-Policy",
        "camera=(), microphone=(), geolocation=(), display-capture=(), usb=(), serial=(), hid=(), \
bluetooth=(), midi=(), payment=(), publickey-credentials-get=(), idle-detection=()",
    ),
];

/// Arguments a Windows host gives WebView2 (`AdditionalBrowserArguments`).
///
/// No name resolves and no address is reached except this computer's own, where
/// the manager's preview is served, so a connection the page should not be able
/// to open fails even if another layer has a hole. WebRTC may use UDP only
/// through a proxy, and there is none.
pub const WEBVIEW2_ARGUMENTS: &str = "--host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE *.localhost\" \
--force-webrtc-ip-handling-policy=disable_non_proxied_udp \
--webrtc-ip-handling-policy=disable_non_proxied_udp \
--dns-prefetch-disable --no-pings --disable-background-networking";

/// Host script that takes WebRTC away from the page. The adapter injects it into
/// every document before any theme script. It is a second layer: a page may find
/// the constructors again in a frame the script did not reach.
pub const WEBRTC_REMOVER: &str = "(() => {
  for (const name of Object.getOwnPropertyNames(window)) {
    if (/^(webkit)?RTC/.test(name)) delete window[name];
  }
})();";
