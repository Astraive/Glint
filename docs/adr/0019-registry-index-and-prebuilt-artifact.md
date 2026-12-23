# ADR 0019: Discover from a registry index, install one prebuilt artifact

- **Status:** Accepted
- **Date:** 2026-12-23
- **Ticket:** SPK-011
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** RECOMMENDED (prebuilt `.glint` release assets when the library grows large)
- **Plan sections affected:** [`glint-library`](../plan/05-distribution/registry-and-glint-library.md), [Cache and browsing](../plan/05-distribution/registry-and-glint-library.md#cache-and-browsing)

## Context

A registry can hold thousands of themes with large previews. The plan leaves
open whether Glint reads it through a small index, a sparse Git checkout, a Git
archive or prebuilt packages. The
[SPK-011 comparison](../research/spikes/registry-performance.md) measured all
four at 1,000 and 10,000 entries on Linux and on Windows 11, with the same
synthetic registry and no network.

At 10,000 entries on Windows 11, median times and payload:

| Strategy | First list | Install after list | Update after install |
|---|---|---|---|
| Index + prebuilt `.glint` | 22 ms, 3,040,076 B | 117 ms, 132,175 B | 140 ms, 3,172,251 B |
| Git archive | 151 ms, 544,564 B | 209 ms, 132,262 B | 370 ms, 676,824 B |
| Filtered sparse Git | 973 ms, 1,975,314 B | 597 ms, 131,797 B | 1,227 ms, 545,117 B |

The order is the same on Linux and at 1,000 entries.

## Decision

1. **Discovery** reads one registry index. Listing and searching never fetch a
   package, a preview or a Git object.
2. **Install and update** fetch exactly one prebuilt `.glint` per package and
   accept it only when its SHA-256 equals the index entry's `integrity`.
3. A registry needs no Git client on the user's machine. Git stays what it is for
   direct sources (`ThemeSource::Git`): one theme from one repository, pinned
   by commit.

This promotes the plan's recommendation of prebuilt artifacts to the rule for
registries, on the evidence above.

## Consequences

- The fastest at every stage, and one format to verify: the artifact goes
  through the same strict reader as a local import.
- The raw index is the largest first download. gzip made it 5.6 times smaller in
  the archive runs, and a conditional request can avoid it. REG-001 should
  use both; neither is measured as part of this strategy.
- A registry has to build and host an artifact for every release. How
  `glint-library` stores them stays with LIB-003 there, and sharding is not
  needed for 10,000 entries on this evidence.
- Not measured: real networks, CDNs, compressed index delivery. A result that
  contradicts this decision needs a new ADR.

## Alternatives considered

- **Filtered sparse Git:** least data for an update, but the slowest at every
  stage, and it needs a Git client.
- **Git archive:** small first list, but slower than the index, and it depends on
  the host offering archives of a subtree.
- **Index only:** cannot install anything.

## Migration notes

None: no public contract changes. The registry index has no published schema yet.
