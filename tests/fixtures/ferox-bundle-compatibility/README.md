# FRX-003 synthetic tuple receipt (fixture rehearsal only)

The [optional bundle boundary](../../../docs/adr/0015-ferox-desktop-bundle-boundary.md)
and [FRX-003](https://github.com/Astraive/Glint/issues/298) call for pinned,
read-only evidence with a contrasting, unavailable and baseline-only case.
These local source-owned JSON documents exercise only the manifest-byte pin,
structural schema and manifest identity checks. The manifest is a stand-in
payload, **not** a packaged `.glint`, native package, or release asset. The
synthetic asset IDs, app/format versions and target image ID are inputs to a
rehearsal, not declarations of released or qualified support. The actual
Glint/Ferox source revisions and Ferox input-lock digest identify the contract
context; they do not attest that these synthetic payloads came from a build.

Run from this directory using Python 3 with the existing `jsonschema` package
(Draft 2020-12, tested with 4.26.0). No package install or network is part of the
rehearsal.

```sh
python -B -m unittest -v test_fixture.py
python -B check_fixture.py
```

The latter writes machine-readable receipts to stdout, never to the fixture
or user state. The checker reads the repository's actual draft
[theme manifest JSON schema](../../../schemas/glint-theme-v1.schema.json)
and requires its exact pinned byte digest. JSON Schema is only a structural check; Glint's
[authoritative Rust negotiation](../../../docs/architecture/manifest-compatibility.md)
is a separate check and is deliberately **Not run** here. Do not use this
helper to accept a real package, perform SemVer negotiation, or select/activate
a bundle.

| Case | Fixture outcome | Interpretation |
| --- | --- | --- |
| matching | `fixture-checks-pass` | SHA-256, actual structural schema, and manifest ID/version/schema pin match. |
| wrongDigest | `rejected` | Byte mismatch; schema and identity checks are not run. |
| wrongSchema | `rejected` | Changed synthetic bytes re-pinned to isolate schema rejection. |
| wrongIdentity | `rejected` | Changed synthetic version re-pinned to isolate manifest identity rejection. |
| unavailableMetadata | `unavailable` | Modeled missing metadata; no candidate bytes checked or fallback substituted. No network request. |
| baselineOnly | `not-run` | No candidate requested; distinct from failed or unavailable input. |

Each receipt records contract revisions, the target tuple, pin/digest, check
statuses, and baseline fixture pin before and after. Tests compare the actual
fixture file bytes before and after all observations. There is no active-user
state or runtime selector to test; this is evidence of read-only fixture
behavior, not of deployed rollback or activation safety. A real result must
also distinguish **unsupported** (a release lacks a matching qualified target
claim) from unavailable, and from **Not run** (no actual observation). The
fixture does not produce a real unsupported or compatible decision.

Real immutable package identity, trusted provenance, container format,
application/SDK negotiation, native/ELF compatibility, Ferox admission and
user activation remain **Not run**. No claimed package is inferred from a
version match, CI build or moving AUR recipe. REL-004, REL-007 and the remaining
FRX-002 integration evidence are separate prerequisites; this rehearsal does
not close them or FRX-003.
