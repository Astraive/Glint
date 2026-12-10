# ADR 0014: Explicit package consent per profile and verified release

- **Status:** Accepted
- **Date:** 2026-12-10
- **Ticket:** CAP-004 (#83)
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** [User trust](../plan/02-architecture/capabilities-permissions-and-errors.md#user-trust), [Security design review](../plan/04-themes/widgets-extensions-and-safe-execution.md#security-design-review)

## Context

One profile may approve a data read without approving an action, and another profile may approve neither. Declarations and host availability describe what a release requests and what the host can do; neither records consent. The existing digest-only rows in storage schema 1–4 have no approved profile.

## Decision

Bind each explicit selection to the profile, installed kind, ID, canonical origin, version, verified archive SHA-256 and exact registered capability. The trusted caller obtains declarations and digest from the same validated package, not from a renderer request. The reader owns one immutable manifest-and-digest pair; the engine only borrows that verified metadata. Derive read/write/present distinctions from the existing registry; do not add wildcards or new capability IDs.

On each operation the trusted dispatcher must check its own fixed capability against both the release's declarations and the current store. A database error never authorizes access. Revocation applies to the next check following commit, not retroactively to an operation already started. A new release never inherits grants; report added and newly mandatory IDs for renewed consent. Replacing an origin is not an update of the same installation. Use the installed origin as an opaque identity value. This decision does not adopt an origin canonicalization scheme, a general install collision or signing policy, or a capability registry policy.

## Consequences and alternatives

A separate exact-release selection costs another decision when upgrading but avoids guessing the user's intent. Sharing by ID, copying digest-only legacy grants, or trusting an activation check would silently widen approval. Migration 005 leaves the old table intact but unread by the permission engine. Deleting a profile or release drops its grants. On database recovery grants are not reconstructed from package bytes.

The portable engine and [synthetic contract tests](../../crates/glint-permissions/tests/consent.rs) implement this decision. No renderer, updater, consent UI, CLI or native service is wired by this change. Follow-up consumers must obtain trusted scope and enforce each operation at dispatch; a successful consent check does not replace host availability or OS permission checks.

## Migration notes

State database 4 → 5 is additive: existing profiles, packages and legacy rows remain, and no approval is inferred. Older clients refuse the newer database rather than operating with missing scope. No manifest, package, IPC or SDK version changes; see the [capability contract](../spec/capabilities-v1.md#package-consent).

**Rust source compatibility.** In the unpublished `glint-package` crate, borrowed reads of `candidate.manifest` and `candidate.sha256`, including copying the digest, still work. Direct mutation of those fields, moving non-`Copy` metadata out, and destructuring them as direct `PackageCandidate` fields no longer work. Borrow through `candidate.verified()` or clone presentation data when an editable copy is needed. These Rust API changes do not alter any package or wire format.
