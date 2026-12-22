# ADR 0013: Independent version streams and pre-release labels

- **Status:** Accepted
- **Date:** 2026-12-10
- **Ticket:** REL-001
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** [Protocol evolution](../plan/02-architecture/process-model-and-ipc.md#protocol-evolution), [Evolution/versioning](../plan/04-themes/manifest-and-glint-package-spec.md#evolutionversioning), [Document maintenance contract](../plan/00-history/decisions-and-open-questions.md#document-maintenance-contract)

## Context

App and SDK releases, manifest validation, and IPC negotiation have
different compatibility boundaries. Glint has development source, but
no app or SDK release has been published and the proposed external
formats are not frozen. REL-001 asks for a named owner, compatibility
guidance, and an explicit maturity label for releases before `1.0.0`.
The plan favors additive changes and gives older themes a documented
compatibility path or a clear incompatibility warning.

## Decision

- Version the application and SDK separately using SemVer. Keep the
  manifest schema's `schemaVersion`, the SDK/runtime `entrypointVersion`,
  and the IPC API version separate from both. Record the project
  maintainer, `@NeerajCodz`, as the owner of these independent streams
  and apply each stream's rule in [VERSIONING.md](../../VERSIONING.md).
- Document a deprecation, affected versions, any replacement or migration
  path, and whether a shim remains supported before removing an
  advertised public interface. Use a tested shim when an older version
  remains supported and needs adaptation. Make incompatibility explicit
  where support is absent. No fixed retention period
  is set, and this policy neither freezes draft contracts nor changes the
  existing IPC-version negotiation in [ADR 0010](0010-interprocess-for-local-ipc.md).
- Label every public `0.x` release **Prototype**, **Alpha**, or **Beta**
  in its title and release notes. The SemVer tag grammar is unchanged:
  an optional SemVer prerelease suffix such as `-rc.N` cannot replace
  the release's maturity label.

This decision records the release documentation policy requested in
REL-001. It does not promote any draft interface or platform to supported
status.

## Consequences

[VERSIONING.md](../../VERSIONING.md) is the authoritative policy for
version streams and migration guidance. [The release process](../release-process.md#semantic-versioning-and-draft-formats)
records the public labeling requirement. Each future incompatible public
contract change still requires its own ADR and migration notes.

## Alternatives considered

- **One version for every surface:** couples releases and compatibility
  unnecessarily. A change to one component would look like a breaking
  change to independent formats or protocols.
- **Use only the tag as the maturity label:** optional qualifiers and
  release-candidate builds would not consistently disclose whether the
  public release is a prototype, alpha, or beta.

## Migration notes

None: no public contract, version identifier, or tag grammar changes.
