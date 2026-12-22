# ADR 0012: Normal merge commits for pull requests

- **Status:** Accepted
- **Date:** 2026-12-10
- **Ticket:** PRJ-001
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** none

## Context

The contribution guide and the repository bootstrap script assumed squash
merges. The repository owner chose normal merge commits for Glint and
glint-library so the original, individually reviewed commits remain visible
on `main` without rewriting history. On 2026-12-10, the GitHub settings for
both repositories were verified to allow merge commits and disallow squash
and rebase merges. That configuration change did not change branch
protections or required checks.

## Decision

- Land pull requests using **Create a merge commit**. Do not squash or rebase
  them into `main`. The merge commit records the integration point; the
  original commits and their subjects remain in the history.
- Keep the existing review and status-check requirements. Resolve review
  conversations and wait for required checks before merging. Do not bypass
  branch protection or rewrite existing history to adopt this policy.
- The pull request title does not replace the individual commit subjects.
  [ADR 0005](0005-conventional-commits-with-ticket-ids.md) still governs
  commit and pull request title conventions and contributor attribution.
  This decision does not change a recommendation in the frozen plan.

## Consequences

History will no longer be linear, and the original commit boundaries
remain available for inspection. The [contribution guide](../../CONTRIBUTING.md),
[governance policy](../../GOVERNANCE.md), [pull request template](../../.github/pull_request_template.md),
[issue conventions](../issue-conventions.md), and [GitHub setup guide](../github-setup.md)
record the new merge policy.

The bootstrap script is unchanged and still requests squash-only merges
and, when configured, linear history. Do not run its `-Apply` mode until the
script is aligned and verified without weakening existing review or
status-check requirements.

## Alternatives considered

- **Squash merges:** a compact history, but replaces the individual
  commits with one new commit on `main`.
- **Rebase merges:** keeps individual changes in a linear history, but
  rewrites commit IDs and does not record a merge commit.

## Migration notes

None: no public contract changes. Existing commit history stays as it is.
