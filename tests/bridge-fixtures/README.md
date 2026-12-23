# Bridge fixtures

What `@glint/sdk` sends and what `glint-renderer` answers, so both sides of the
[bridge protocol](../../packages/sdk/README.md#bridge-protocol-version-1) are
checked against the same text. Written by hand, MIT, no personal data.

- `exchanges.json`: requests with the answer of a host in the state that `host`
  describes. `cargo test -p glint-renderer --test bridge_protocol` sends each
  `request` to the real bridge, and `packages/sdk/test/fixtures.test.ts` checks
  that the client sends exactly that and accepts the answer.
- `requirements.json`: the capability behind each topic and each write.
