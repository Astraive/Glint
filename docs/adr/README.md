# Architecture decision records (ADRs)

ADRs are the additive change log for decisions about Glint. The planning archive under [`docs/plan/`](../plan/README.md) is the **frozen baseline** (snapshot 2026-11-23): it is never edited to record a change. Anything that revises, narrows, confirms or promotes a plan statement is recorded here instead, and the ADR links back to the plan section it affects.

## Decision register

| ADR | Title | Status | Date |
|---|---|---|---|
| [0001](0001-single-process-mvp-with-separate-crates.md) | Single-process MVP with separate crates | Accepted | 2026-11-23 |
| [0002](0002-windows-11-only-hands-on-test-host.md) | Windows 11 is the only hands-on test host | Accepted | 2026-11-23 |
| [0003](0003-ui-sdk-for-glint-manager-ui.md) | UI SDK for Glint's own manager and settings UI | Superseded by 0011 | 2026-11-23 |
| [0004](0004-plan-docs-frozen-changes-via-adrs.md) | Plan docs are a frozen baseline; changes go through ADRs | Accepted | 2026-11-23 |
| [0005](0005-conventional-commits-with-ticket-ids.md) | Conventional commits with external ticket IDs | Accepted | 2026-11-23 |
| [0006](0006-package-identity-and-origin-collisions.md) | Package identity and cross-origin collision policy | Proposed | 2026-11-23 |
| [0007](0007-dirs-for-os-path-resolution.md) | `dirs` for OS configuration, data and cache paths | Accepted | 2026-11-23 |
| [0008](0008-rusqlite-with-bundled-sqlite-for-state.md) | rusqlite with bundled SQLite for the state database | Accepted | 2026-11-23 |
| [0009](0009-frozen-v1-capability-registry.md) | Frozen v1 capability registry | Accepted | 2026-12-17 |
| [0010](0010-interprocess-for-local-ipc.md) | `interprocess` for the local IPC transport, with a versioned JSON envelope | Accepted | 2026-11-24 |
| [0011](0011-manager-ui-stack-tauri-react-ui-sdk.md) | Manager UI stack: Tauri 2, React 19, UI SDK and Vite, with exact pins | Accepted | 2026-11-25 |
| [0012](0012-normal-merge-commits.md) | Normal merge commits for pull requests | Accepted | 2026-12-10 |
| [0013](0013-version-streams-and-pre-release-labels.md) | Independent version streams and pre-release labels | Accepted | 2026-12-10 |
| [0014](0014-profile-scoped-package-consent.md) | Explicit package consent per profile and verified release | Accepted | 2026-12-10 |
| [0015](0015-ferox-desktop-bundle-boundary.md) | Optional Ferox desktop bundle boundary | Accepted | 2026-12-18 |
| [0016](0016-scoped-theme-settings-and-context.md) | Scoped theme settings, tokens, channels and render context | Proposed | 2026-12-17 |
| [0017](0017-renderer-and-host-backends.md) | Renderer and host backends per operating system | Proposed | 2026-12-22 |
| [0018](0018-ureq-and-rustls-for-https.md) | `ureq` with rustls and the system's certificate trust for HTTPS | Proposed | 2026-12-23 |
| [0019](0019-registry-index-and-prebuilt-artifact.md) | Discover from a registry index, install one prebuilt artifact | Accepted | 2026-12-23 |
| [0020](0020-package-and-registry-signing.md) | Package and registry signing, trust words and revocation | Proposed | 2026-12-23 |
| [0021](0021-git-client-without-git.md) | A small Git client of Glint's own for theme sources | Proposed | 2026-12-23 |
| [0022](0022-optional-status-tokens.md) | Optional status colours in the token contract | Proposed | 2026-12-23 |
| [0023](0023-variants-dependencies-integrations.md) | Variants, dependencies and integration intents of a theme | Proposed | 2026-12-23 |

Every new ADR must add a row to this table in the same change. The original plan-era register of what was decided versus only recommended stays at [`docs/plan/00-history/decisions-and-open-questions.md`](../plan/00-history/decisions-and-open-questions.md); ADRs 0001 to 0005 record the decisions already made at that snapshot.

## When to write an ADR

Write one when a change:

- alters, contradicts, narrows or confirms a statement in `docs/plan/` (including promoting a `RECOMMENDED` or `RESEARCH REQUIRED` item to a decision);
- changes a **public contract**: the manifest/`glint.json` schema, the `.glint` package format, the SDK API, the capability/permission model, or IPC command names;
- picks or changes a platform support policy, test-host policy, toolchain, or a major dependency;
- changes repository process (commit rules, branching, release rules).

Do not write one for routine implementation inside an agreed design, bug fixes, or wording edits to non-plan docs.

Accuracy labels (`CONFIRMED`, `RECOMMENDED`, `RESEARCH REQUIRED`, `NOT GUARANTEED`) keep their plan meaning. Never promote a recommendation silently: promotion is itself an ADR, backed by evidence (a spike report, test result or explicit owner decision).

## Statuses

| Status | Meaning |
|---|---|
| Proposed | Under discussion; not binding. Implementation must not depend on it. |
| Accepted | Binding. The register row, the dependent specs and the code agree with it. |
| Superseded | Replaced by a later ADR, named in the `Superseded by` field. The text is kept unchanged for history. |

## Numbering and files

- Four-digit, zero-padded, sequential numbers; the next number is one above the highest in the register. `0000` is reserved for the template.
- File name: `NNNN-short-kebab-title.md`. Never renumber or reuse a number.
- An accepted ADR is not rewritten. To change a decision, add a new ADR that supersedes it, set the old status to `Superseded` and fill in `Superseded by`. Only the status line, the link and typo fixes may change in an old ADR.

## Process

1. Copy [`0000-template.md`](0000-template.md) to the next number with status `Proposed`.
2. Open it in a pull request titled `docs(adr): <subject> [TICKET-ID]`.
3. On acceptance, set status and date, add the register row above, and update every dependent spec, doc or schema in the same pull request. Public manifest, SDK or capability changes also need the contract docs updated and a migration note (see the template).
4. If an ADR replaces an earlier one, update that ADR's status and the register in the same pull request.

Do not edit anything under `docs/plan/` as part of an ADR; the ADR is the record of the difference.
