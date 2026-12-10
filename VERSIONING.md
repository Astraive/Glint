# Versioning Policy

Glint tracks **application versions and format/protocol contracts independently** so a bug-fix or UI patch never silently breaks saved profiles, `.glint` packages, SDK-built themes, or IPC boundaries. Release execution, signing key custody, and distribution are governed by [docs/release-process.md](docs/release-process.md).

All format and schema versions below are **proposals from the planning archive** ([docs/plan/04-themes/manifest-and-glint-package-spec.md](docs/plan/04-themes/manifest-and-glint-package-spec.md), [docs/plan/README.md](docs/plan/README.md)); none is a frozen external standard.

## Current Pre-Release Status

- **Application / CLI:** Development source exists; no application or CLI release has been published.
- **Package, manifest, SDK, registry, profile, config, and IPC contracts:** Draft only, not frozen.

## Independent Version Streams

The project maintainer, `@NeerajCodz`, owns each stream under [the repository's governance model](GOVERNANCE.md#roles-and-responsibilities). Changing one stream does not change the others by default.

| Stream | Owner | Scheme | Current State | Stability Rule |
| --- | --- | --- | --- | --- |
| Application and CLI (`glint`) | `@NeerajCodz` | Semantic Versioning (`MAJOR.MINOR.PATCH[-prerelease]`) | Unreleased | Follows SemVer once `0.1.0` begins; after `1.0.0`, breaking CLI or host behavior requires a major bump. |
| `.glint` package format | `@NeerajCodz` | Integer `schemaVersion` of the container | Draft | Frozen only after the reader/packer, validator, installer and cross-platform path conformance agree; extraction limits are part of the contract. |
| `glint.json` manifest schema | `@NeerajCodz` | Integer schema version (`schemaVersion`) | Draft | New fields are additive within a version; semantic changes require a new schema version and a documented migration. |
| SDK (`@glint/sdk`) | `@NeerajCodz` | SemVer plus an integer `entrypointVersion` | Draft | After SDK `1.0.0`, a breaking public SDK change requires an SDK major bump. The entrypoint version declares the host runtime contract; hosts report which entrypoint versions they support. |
| Registry index schema | `@NeerajCodz` | Integer schema version | Draft | Versioned independently in the registry; clients reject unknown major schema versions explicitly rather than guessing. |
| Profile schema | `@NeerajCodz` | Integer schema version | Draft | Profiles lock package version and hash; migrations preserve backups and never rewrite packages in place. |
| Local IPC protocol | `@NeerajCodz` | Integer API version (`api_version` in wire messages; `apiVersion` in the plan) | Draft | Clients and daemon negotiate the highest common version; an incompatible change requires its own API-version bump. |
| Config schema | `@NeerajCodz` | Integer schema version | Draft | Migrations preserve user backups and tolerate downgrades read-only where feasible. |

Example identifiers such as `schemaVersion: 1` or `@glint/sdk` in the plan are design examples, not published packages.

## Deprecation, Compatibility, and Shims

Prefer changes that existing supported readers and clients can accept, using feature or version negotiation where applicable. Keep the SDK's SemVer and `entrypointVersion`, the `glint.json` schema version, and the IPC API version independent. Follow [ADR 0010](docs/adr/0010-interprocess-for-local-ipc.md#decision) for IPC negotiation; a server continues to implement each version it advertises.

Before removing support for a public interface, document the deprecation, affected versions, any replacement or migration path, and whether a compatibility shim is supported. Record incompatible public contract changes in an [ADR with migration notes](docs/adr/README.md#process), and call out breaking changes in [CHANGELOG.md](CHANGELOG.md). Use a tested shim when an older version remains supported and needs adaptation. If a version is unsupported, report the incompatibility clearly rather than guessing, silently changing behavior, or advertising unsupported compatibility. No fixed deprecation window or shim retention period has been set. Draft contracts are not frozen by this policy.

## Pre-Release Identifiers and Format Freeze

1. **Pre-`1.0.0` releases:** label every public `0.x` release **Prototype**, **Alpha**, or **Beta** in its title and release notes. This maturity label does not change the existing SemVer tag format (`0.MINOR.PATCH[-alpha.N|-beta.N|-rc.N]`). An optional SemVer prerelease suffix such as `-rc.N` cannot replace the maturity label. Minor releases may adjust internal crate APIs and draft schemas before any format-freeze gate passes, always documenting breaking changes in [CHANGELOG.md](CHANGELOG.md).
2. **Format freeze:** a format is frozen only after reference implementations, validators, fixtures (including hostile-archive tests), and the official library integration agree, with the evidence recorded at the relevant quality gate.
3. **Compatibility vs. validity:** a syntactically valid package can still report incompatibility with an older runtime, an unsupported platform, or a missing capability. Incompatible items must explain why rather than silently altering behavior.
4. **Downgrade and rollback safety:** rolling back an application binary must not destructively overwrite newer configuration or package data; read-only inspection and safe fallback (default theme, safe mode) remain available where feasible.
5. **Library repository cadence:** `Astraive/glint-library` releases and registry snapshots are versioned independently of the application and declare which schema and entrypoint versions they target ([docs/release-process.md](docs/release-process.md)).
