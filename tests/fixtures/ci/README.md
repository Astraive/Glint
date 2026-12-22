# CI gate fixtures

Recorded input for the npm advisory gate (REL-010). `scripts/tests/check-npm-advisories.test.mjs` replays it without network access. Nothing here is ever installed.

| File | Content |
|---|---|
| `vulnerable-pnpm-lock.yaml` | A hand-written lockfile: `async` 2.6.3 (direct) and `lodash` 4.17.15 (transitive), both with known advisories |
| `clean-pnpm-lock.yaml` | The same graph on `async` 2.6.4 and `lodash` 4.18.1, which no recorded advisory affects |
| `npm-advisories.json` | The npm registry's answer for the vulnerable pair, recorded on 2026-12-22 from `https://registry.npmjs.org/-/npm/v1/security/advisories/bulk` and reformatted |

The advisory records come from the GitHub Advisory Database (CC BY 4.0). The lockfiles contain only package names, versions and integrity hashes; repository license (MIT).
