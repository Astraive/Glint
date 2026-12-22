# ADR 0016: Scoped theme settings and read-only render context

- **Status:** Proposed
- **Date:** 2026-12-17
- **Ticket:** [SDK-005](https://github.com/Astraive/Glint/issues/156)
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** [Theme-owned shared state](../plan/04-themes/sdk-and-react-authoring.md#theme-owned-shared-state)

## Context

SDK-005 calls for package-scoped settings without global JavaScript
storage or filesystem access. The portable SDK does not authenticate
a theme, select an origin, or own installed state. A production adapter
must supply a bridge already bound to a verified package identity and
the authorized runtime context. [ADR 0014](0014-profile-scoped-package-consent.md)
still governs consent; a typed client method does not grant it.

## Proposed decision

Add three optional bridge v1 operations using the existing correlated
request and result envelopes. Older hosts may return a typed
`unsupported` error; the SDK does not create a local fallback.

| Operation | Request parameters | Successful result |
| --- | --- | --- |
| `theme.storage.get` | Flat setting key only | A bounded scalar, or `null` for an absent key in the current scope |
| `theme.storage.set` | Flat setting key and scalar | `null` acknowledgement from the scoped host |
| `theme.context.get` | Empty object | Read-only platform, scale, bounds, reduced motion and locale snapshot |

A flat setting key is 1–64 ASCII characters, starts with a letter, and
uses only letters, digits, underscores and hyphens. Values are booleans,
finite numbers, or strings up to 1024 UTF-16 code units.
The client validates these inputs and returned values, but the trusted
host independently enforces scope, authorization and storage quotas.
The request has no namespace, path, package ID, or origin field.
Writes are not retried or simulated. Context is a projection, not a
grant list; it cannot create new permissions or expose unrelated host
fields.

## Consequences

Fake scoped ports can verify that two fixture themes' same-key settings
stay distinct and that reduced-motion data is host supplied. This
does not establish deployed adapter partitioning, persistence,
per-release consent, tokens, core channels, or native support. Real
host binding and verification remain required before ticket closure.

## Alternatives considered

- Browser storage or filesystem paths: these provide neither the agreed
  host-controlled namespace nor its consent boundary.
- A theme-supplied package ID: this delegates identity to the wrong
  side of the bridge. The host selects the namespace instead.

## Migration notes

The unchanged base v1 methods and result envelopes remain compatible.
A new consumer must handle unsupported settings/context methods on
hosts without this optional facet; no automatic storage migration or
client fallback is introduced.
