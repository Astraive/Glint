# ADR 0018: `ureq` with rustls and the system's certificate trust for HTTPS

- **Status:** Proposed
- **Date:** 2026-12-23
- **Ticket:** REG-001, SRC-005
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none; the plan names no HTTP client
- **Plan sections affected:** [Git download approach](../plan/05-distribution/sources-and-download-strategies.md#git-download-approach), [Cache and browsing](../plan/05-distribution/registry-and-glint-library.md#cache-and-browsing)

## Context

Until now nothing in Glint used the network. Registry indexes, previews and
`.glint` links need `GET` requests over `https` that are bounded in size and
time, never leave `https`, and never reach an address on the user's own
computer or network ([threat model](../security/threat-model.md) B6.1, B6.2,
B6.10). Glint's Rust code is synchronous threads without an async runtime.

## Decision

1. **Client.** `crates/glint-sources/src/http.rs` is the only network client.
   It uses `ureq` `3.6.0` without default features, pinned exactly. The CLI
   makes the requests; the core never does.
2. **TLS.** rustls with its default provider `aws-lc-rs`, which has the hybrid
   post-quantum key exchange, and `rustls-platform-verifier`, so
   certificates are checked with the trust store of the operating system. An
   organisation's own authority works and Glint ships no root list that would
   go stale.
3. **Addresses.** Glint follows redirects itself and checks every address with
   the rules for source URLs. A resolver around `ureq`'s drops loopback, private,
   link-local and other special addresses, and `ureq` connects to what the
   resolver returned, so a second lookup cannot change it. The resolver trait is
   in `ureq`'s `unversioned` module, which may change in a minor version: that is
   why the pin is exact.
4. **Proxies.** Glint reads the environment itself: the first of `HTTPS_PROXY`,
   `ALL_PROXY` and `HTTP_PROXY` that is set names an HTTP proxy for everything
   but the hosts in `NO_PROXY`. Behind a proxy the proxy looks names up. A SOCKS
   proxy, or a value Glint does not understand, makes every request fail:
   `ureq` would connect directly, past the proxy the user asked for.

## Consequences

- 38 crates join `Cargo.lock`, many for other targets. All are under allowed
  licenses except `webpki-root-certs` (CDLA-Permissive-2.0), which
  `rustls-platform-verifier` uses for WebAssembly only and no Glint target
  builds; `cargo deny` checks the targets Glint has.
- `aws-lc-sys` compiles C and assembly, so builds need a C compiler, as they do
  for the bundled SQLite, and take about a minute longer the first time. It
  brings its own assembled objects for Windows, so NASM is not needed.
- Raising `ureq` needs `cargo test -p glint-sources`, which holds the address
  rules, the limits and the redirects.
- Responses are not compressed. An index of 10,000 entries is about 3 MiB
  ([SPK-011](../research/spikes/registry-performance.md)) and is downloaded only
  when it changed.

## Alternatives considered

- **`reqwest`** (already in the lockfile through Tauri): its blocking client
  starts a Tokio runtime, and the CLI would link that for one request.
- **`ureq` with `webpki-roots`**: smaller, but ignores the system's trust and
  needs a license exception for the root list.
- **The `ring` provider**: smaller, but rustls 0.23.48 deprecated it because it
  has no post-quantum algorithms.
- **`native-tls`**: links the distribution's OpenSSL on Linux, whose version
  Glint would not control.
- **The `git` or `curl` program**: the user would have to have it, and its
  configuration could change what a request does.
