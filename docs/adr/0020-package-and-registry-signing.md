# ADR 0020: Package and registry signing, trust words and revocation

- **Status:** Proposed
- **Date:** 2026-12-23
- **Ticket:** SEC-005
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none (answers "Registry index signing/trust revocation" under Unresolved)
- **Plan sections affected:** [Library management governance](../plan/05-distribution/registry-and-glint-library.md#library-management-governance), [Unresolved](../plan/05-distribution/registry-and-glint-library.md#unresolved), [Source provenance](../plan/05-distribution/sources-and-download-strategies.md#source-provenance)

> **Maintainer sign-off needed.** The pinned key is the maintainer's to create
> and keep, and it decides what Glint calls official. Until this ADR is
> *Accepted* and implemented, everything stays `unsigned`.

## Context

Glint verifies what a package *is*: the installer records the SHA-256 digest
of the archive and one origin per package ([ADR 0006](0006-package-identity-and-origin-collisions.md)).
It cannot verify who published it. The [threat model](../security/threat-model.md)
leaves four hazards to signing: a misleading identity (B3.6), a registry that
impersonates the official library (B6.6), an old or frozen index (B6.7) and a
downgrade (B8.6). The plan asks that `official` and `verified` have defined
meanings and that neither is claimed before signing exists.

Constraints: verification works offline, needs no account or online service,
and independent authors can publish without asking the Glint maintainers.
No key exists today, and no registry client either (REG-001).

## Decision

### Words

These are the only trust words Glint's own interfaces use. Each is computed by
Glint. A package's manifest cannot set one, and an `author` field never counts.

| Word | Meaning |
|---|---|
| `unsigned` | No signature was checked. The digest still pins the bytes. |
| `signed` | A valid signature by the key recorded for this package's origin. It says "the same publisher as last time", not who that is. |
| `verified` | The package is listed in a registry index signed by the key that this Glint pins for that registry, and the archive's digest equals the entry's `integrity`. It says "exactly what this registry published". |
| `official` | `verified` by the bundled official registry, whose signed entry also marks the package as made by the Glint maintainers. A community theme in the official library is `verified`, not `official`. |

None of them says that a package is safe or was reviewed. Permissions and the
sandbox apply to all four alike. `featured` is an editorial choice of a
registry and never appears as a trust word.

### Signatures

- **Scheme:** Ed25519 detached signatures in [minisign](https://jedisct1.github.io/minisign/)'s
  file format. The signature covers the exact bytes of the file.
- **Registry index:** `registry.json.minisig` next to `registry.json`. Because
  each entry carries the archive's digest, one signature covers every package
  in the index, and a registry's packages need no signature of their own.
- **Packages from elsewhere:** an optional `<name>.glint.minisig` next to the
  archive. The first signed install records the key with the package's origin;
  a later release from that origin that is unsigned or signed by another key is
  refused until the user decides, as for an origin collision.
- **Git tags:** not a trust input. A tag can move and its signature covers a
  commit, not the archive that Glint installs. Git sources stay pinned by
  commit and digest; authors may sign tags for their readers.

### Keys

- Glint ships the official registry's public key in its read-only bundled
  configuration. A custom registry's key is shown and confirmed when the user
  adds the registry. A registry without a key works and its packages are
  `unsigned`.
- A signed index may name one next key. Glint then accepts either, so a
  planned change needs no Glint release. A leaked official key is replaced by a
  Glint release, which is the root of this trust.
- The private key signs only in a protected release job and is never in a
  repository ([release process](../release-process.md)).

### Freshness

A signed index holds an increasing `sequence` and an `expires` date. Glint
refuses an index whose sequence is lower than the last one it accepted. An
expired index can still be browsed, shown with its age, but new installs from it
are not `verified`. Installed packages keep working offline.

The accepted sequences and the accepted revocation list belong to the key that
signed them. When a Glint release replaces a leaked key, both start again under
the new key. Otherwise whoever had the leaked key could sign a huge sequence, or
revoke every release, and Glint would refuse the real index for ever. A planned
change through the next key keeps them.

### Revocation

- A registry publishes `revocations.json`, signed with the same key and with its own
  `sequence`. An entry names the package `kind` and `id`, one `digest` or all
  releases, a reason and a date.
- An entry applies only to packages whose recorded origin is that registry. No
  registry can revoke another one's packages or a local import.
- A revoked release cannot be newly installed, updated to or activated. An
  installed one is flagged with the reason; it is never deleted, and an active
  theme is switched off only when the user says so.
- With no network the last accepted list applies, shown with its age.
- Entries are never removed. Glint refuses a list that lost one it has accepted
  under the same key.

Delivery and storage are [SEC-008](https://github.com/Astraive/Glint/issues/240).

### Until this is implemented

`SigningStatus` in `glint-sources` keeps its one value, `Unsigned`, and gains
another only together with the code that verifies it. The manager's package
details say that a package is unsigned and that Glint cannot check who published
it; an unknown value is shown as not checked. No interface shows `signed`,
`verified` or `official`.

## Consequences

- One key and one signing step cover the whole library. Authors need no key.
- Trust in library packages is trust in the registry's key: whoever holds it can
  publish anything as `verified`. Hence the custody rule and the short list of words.
- Key recorded on first use means that the first signed install is not
  protected against an impostor. The interface must not suggest otherwise.
- Follow-ups: REG-001 checks the index signature, sequence and expiry; REG-005
  ships the key; CAT-006 signs in the library; MGR-005 shows the words; SEC-008
  delivers revocations. Each adds the fields it needs to the registry index
  schema, which does not exist yet.

## Alternatives considered

- **Sigstore (keyless):** proves a CI identity, which fits the library well, but
  verification needs a transparency log and a trust root that updates online, and
  a much larger verifier in the installer.
- **The Update Framework (TUF):** solves rollback, freeze and key compromise
  completely with four roles. Sequence, expiry and one next key cover the cases
  above with one key and two files. If the library ever needs several signers,
  that is the design to move to.
- **OpenPGP, or signatures on Git tags:** a large format for the same primitive, and
  the tag problem described above.
- **A signature on every package only:** cannot detect an old index and
  asks every author to keep a key.
- **HTTPS and digests alone:** what exists now. A compromised host can serve a
  different index with matching digests.

## Migration notes

None: no public contract changes. Signature files and index fields are
additions, and every installed package stays `unsigned`.
