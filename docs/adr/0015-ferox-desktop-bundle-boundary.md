# ADR 0015: Optional Ferox desktop bundle boundary

- **Status:** Proposed; awaiting acceptance from the Glint and Ferox owners
- **Date:** 2026-12-17
- **Ticket:** [FRX-001](https://github.com/Astraive/Glint/issues/296)
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none; does not claim a native Linux support tier
- **Plan sections affected:** [Linux install realities](../plan/03-platforms/linux-architecture.md#linux-install-realities), [shared guarantees](../plan/03-platforms/compatibility-matrix.md#shared-guarantees-glint-should-be-able-to-keep)

## Context

[Glint](../ecosystem/ferox-integration.md) is a standalone customization
platform. Ferox may select it as a desktop default without making it a
requirement of the image or substituting it for the desktop, compositor, or
system package manager. The [Ferox host and package boundary](https://github.com/Astraive/Ferox/issues/7)
remains Ferox-owned.

[Glint versioning](../../VERSIONING.md) keeps application, package format,
manifest, SDK, profile, config and IPC contracts independent.
[Manifest negotiation](../architecture/manifest-compatibility.md#independent-version-axes)
already compares schema, host application, SDK and renderer entrypoint
versions independently. No published Glint release was listed at proposal
time. The [release process](../release-process.md) does not establish a Linux
release artifact, production signing, or hands-on Linux support. This ADR
defines how to evaluate a candidate, not a candidate to ship.

## Proposed decision

Ferox selects from Glint-published immutable artifacts. Its selection record
pins all of the following:

- The Glint release tag and source commit, exact asset identifier and file
  name, intended OS/architecture/host variant, and SHA-256 of those exact
  bytes. No moving branch, `latest` URL, version range in place of the
  selected artifact, or fetch from an undeclared registry. Check artifact
  bytes against the pin before selection; matching a digest does not replace
  required provenance, trust, or redistribution checks.
- The exact Glint application SemVer and the package and manifest schema
  revisions the chosen bundle actually uses. Compare each supplied format
  to the selected host's supported revisions; do not infer one from another.
  For content requiring the SDK or programmable renderer, record the SDK
  version and renderer entrypoint revision and require both to negotiate
  with the host. Omit those axes only for content that never uses them.
  Use existing Glint version negotiation, not a Ferox-specific manifest or
  a new configuration layer.
- The exact target tuple the Glint release declares verified and the Ferox
  scope for which it was selected. A successful build, package installation
  or hosted compile is not native support evidence. If there is no matching
  qualified target, return unsupported rather than attempt activation.

| Party | Owns and can reject |
| --- | --- |
| Glint maintainer | Release identity, compatible contract declarations, feature and host support evidence, and Glint's standalone app, defaults and runtime. Can reject an unsupported candidate or decline to publish. |
| Ferox maintainer | Image/package selection, trusted-source and redistribution decisions, host qualification, package lifecycle and desktop fallback. Can omit a candidate for any failed or missing check. |
| User | Optional first activation in the desktop experience and existing per-user profile, config and permission choices. A selected bundle is not an activation, replacement of defaults in standalone Glint, grant, or autostart. |

### Decision rows for review

Use synthetic values to check these decisions. No artifact needs to be
downloaded, installed or activated. If multiple conditions apply, apply the
rows top to bottom and report the first failing stage.

| Input | Selection result | Resulting state |
| --- | --- | --- |
| Headless or explicitly no Glint | Skip without looking up an asset. | Normal host path, no Glint changes. |
| A desktop candidate is requested, but no pinned asset is available offline | Report unavailable; do not look up or substitute an unpinned asset. | Keep the existing selection or the normal no-Glint path. |
| Asset exists, but tag/asset identity, digest, or required provenance does not match | Reject this candidate. | No install or activation; retain prior safe state. |
| Pinned bytes match, but the host tuple is not qualified | Report unsupported target with the mismatched tuple. | No activation; keep the existing desktop. |
| Target is qualified, but a manifest/package revision is unknown or SDK, app or entrypoint negotiation fails | Report incompatible with the failing axis; malformed content remains invalid, not incompatible. | No activation or user-data migration. |
| Previous Glint candidate still meets every current pin, provenance, host and contract check | It remains selectable after explicit review; older does not mean compatible by default. | No implied downgrade, permission grant, or settings rewrite. |
| Valid pin, evidence and compatible tuple | Candidate may be offered offline for separate activation. | Existing settings and grants stay unchanged; skipping is valid. |

## Consequences

Ferox can choose, defer or omit a bundle without coupling its image cadence
to Glint releases. Glint does not install system packages, require a Ferox
build, or take over the user's desktop. If an upgrade has no compatible
candidate, keep existing user data intact and use the normal safe host path;
never silently select or activate an older or newer bundle.

Accepting this proposal requires both project owners to review the decision
rows and the ownership split. [FRX-002](https://github.com/Astraive/Glint/issues/297)
can then evaluate a separate offline defaults fixture. This record does not
authorize changes to the image, package tooling, standalone defaults or CI.

## Alternatives considered

- Track a moving Glint branch or choose the latest release. That leaves
  offline builds without a reproducible artifact or clear compatibility check.
- Ship a Ferox-specific fork, schema or privileged configuration layer. That
  undermines the standalone contract and changes precedence for existing users.

## Migration notes

None: no public contract changes.
