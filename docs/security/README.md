# Security documentation

Design-time security material for Glint. To report a vulnerability, use the
private route in [SECURITY.md](../../SECURITY.md), never a public issue.

| Document | Ticket | Status |
|---|---|---|
| [Threat model](threat-model.md) | SEC-001 | Revision 7: unreleased development evidence, published hazard owners and open release gates; not release sign-off |
| [Theme renderer policy](renderer-policy.md) | RND-001, RND-002 | What theme code may load, what each engine enforces and the gaps; no product host yet |
| [Package fixtures](package-fixtures.md) | PKG-002 | Hostile archives and their expected error codes |
| [Fuzzing](fuzzing.md) | SEC-007 | Runs in CI; how to handle a finding |
| [Audit before 1.0](audit-1.0.md) | SEC-006 | Not passed: what is missing, and the script that checks the rest |

## Maintaining the threat model

- Keep every threat row's status honest: **Implemented** needs a product code
  path and a named test, **Prototyped** means spike code only, **Planned**
  means a design statement and an owner ticket.
- When a ticket lands a control, update its row and the
  [evidence index](threat-model.md#evidence-index) in the same pull request.
- Re-run the model when a [review trigger](threat-model.md#review-triggers)
  fires, and bump its revision.
- Spike evidence lives in [docs/research/spikes](../research/spikes/README.md);
  design sources live in [docs/plan](../plan/README.md), which this folder
  never edits.
