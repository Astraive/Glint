# Security audit before 1.0

**Result on 2026-12-23: not passed.** Glint is not ready for a 1.0, and this
page says what is missing (SEC-006). It is updated with each audit.

## What is checked by a program

`python scripts/security-audit.py --issues Astraive/Glint` fails on the first
five; the release checklist runs it without the last one.

| Check | 2026-12-23 |
|---|---|
| Every test that the [threat model](threat-model.md) names as evidence exists | pass, after one stale name (B9.1) was corrected |
| Every hazard has an owner | pass |
| Only `glint-sources` can reach the network | pass |
| The manager's page is granted nothing but its own commands | pass |
| No P0 security issue is open | **fail**, see below |

Its tests cover the rest:

| Part | Tests |
|---|---|
| Permission names: the frozen registry, the SDK's types and the specification agree | `cargo test -p glint-platform` |
| Bridge: the methods, the capability behind each and what a hostile page tries | `cargo test -p glint-renderer --test bridge_protocol --test bridge_security` |
| Manager: every command is refused to another origin | `cargo test -p glint-desktop` |
| Hostile packages, 100 and more | `cargo test -p glint-package --test security --test zip_edge_cases --test references` |

## Open P0 security issues

#122, #133, #153, #154, #157, #193 and #199. For most of them the code is on
`main` and tested on hosted machines; what is missing is named in each issue. The
one that blocks a release for sure is **#199**: no native host shows a theme yet,
so the isolation of a theme's page has been shown in the browser engine's tests
and not in the product.

## Residual risks

The script prints every threat whose control is not finished: 45 of 81 on this
day. R1 to R10 in the [threat model](threat-model.md#residual-risks) stay even
when all are. The weightiest today:

- **Packages and registries are not signed.** A person who controls a source can
  replace a theme's next version. Glint compares digests and names the origin.
- **The core and the renderers' host share one process** (COR-007). A page that
  breaks out of the engine has the rights of the user.
- **Memory and processor time of a theme have no limit** (SEC-004). Requests do.
- **The Glint programs are not signed** (REL-007, REL-005).

## Before the next audit

Someone who did not write the code reads the bridge, the package reader and the
IPC server, tries the hostile fixtures on Windows 11, and signs this page with
the commit they looked at.
