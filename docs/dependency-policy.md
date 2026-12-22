# Dependency policy

How Glint keeps its dependencies fresh and refuses known-vulnerable ones. REL-009 owns updates and pins; REL-010 owns the npm advisory gate. Licenses are covered by the [license policy](legal/license-policy.md).

## Updates

Dependabot ([dependabot.yml](../.github/dependabot.yml)) opens weekly pull requests for Cargo (the workspace and `fuzz/`), npm, GitHub Actions and the pip packages CI uses. It does not watch the pnpm lockfile of the WebView2 spike (`spikes/webview2-baseline/web`): that spike is finished, and its versions belong to the measurements it recorded. The npm advisory gate still audits it.

1. **Title.** A Dependabot pull request must end with `[REL-009]`, for example `build(deps): bump tempfile from 3.27.0 to 3.28.0 [REL-009]`. Dependabot cannot add the suffix, so a maintainer renames the pull request before merging. The title check fails until then and reruns on the edit. Merges follow [ADR 0012](adr/0012-normal-merge-commits.md): a merge commit, not a squash.
2. **Review.** Read the changelog of every direct dependency that moves. A green run, the advisory gate included, is necessary but never sufficient: no dependency bump merges automatically.
3. **Follow-up.** Refresh the [third-party inventory](legal/third-party-inventory.md) when the lockfiles change. When a change moves a dependency that the fuzz targets share, run `cargo update --workspace --manifest-path fuzz/Cargo.toml` too.

## Pins

[`scripts/check-dependency-policy.py`](../scripts/check-dependency-policy.py) runs on every pull request and fails when one of these no longer holds:

- **GitHub Actions** are pinned to a full commit SHA, with the version in a comment. Dependabot updates both.
- **UI SDK** is a beta, so `@ui-sdk/react` and `@ui-sdk/core` stay on one exact version. An upgrade is deliberate: follow the steps in [ADR 0011, item 7](adr/0011-manager-ui-stack-tauri-react-ui-sdk.md), which include reading the changelog and a hands-on launch on Windows.
- **Dependabot** watches every ecosystem listed above.

## Advisories

| Ecosystem | Gate | Fails on |
|---|---|---|
| Cargo | `cargo deny check advisories`, job "Dependency policy"; the fuzz workspace in the "Fuzzing" workflow | Any RustSec advisory or yanked crate |
| npm | [`scripts/check-npm-advisories.mjs`](../scripts/check-npm-advisories.mjs), job "npm advisories" | An advisory of `moderate`, `high` or `critical` severity |
| pip (CI only) | `pip-audit`, workflow "Security analysis" | Any known vulnerability |

All of them run on pull requests and every Monday, so a new advisory surfaces without a code change.

The npm gate reads the pnpm lockfile, so it covers direct and transitive packages, production and development alike, and installs nothing. Development packages get no higher threshold because they run on contributor machines and in CI. `low` and `info` advisories are printed but do not fail. If the registry cannot be reached or the lockfile cannot be read, the job fails: no answer is not a pass. Run it locally with `pnpm audit:check`.

### Excepting an npm advisory

Prefer an upgrade, or an override in [`pnpm-workspace.yaml`](../pnpm-workspace.yaml). If neither exists, add an entry to [`.github/npm-advisory-exceptions.json`](../.github/npm-advisory-exceptions.json) in a reviewed pull request:

```json
[
  {
    "package": "example-package",
    "advisory": "GHSA-aaaa-bbbb-cccc",
    "reason": "Only used by the type generator, which reads no untrusted input. Fix tracked in REL-123.",
    "expires": "2027-01-31"
  }
]
```

All four fields are required, and `expires` may be at most 90 days away. The entry covers that advisory for that package only. After its last day the gate fails, even if nothing matches the entry any more, so remove it once the fix is in.

A clean audit means that no advisory is published for the locked versions. It does not prove that they are free of vulnerabilities.
