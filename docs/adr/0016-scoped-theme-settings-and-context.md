# ADR 0016: Scoped theme settings, tokens, channels and render context

- **Status:** Proposed
- **Date:** 2026-12-17, revised 2026-12-23
- **Ticket:** [SDK-005](https://github.com/Astraive/Glint/issues/156)
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** [Theme-owned shared state](../plan/04-themes/sdk-and-react-authoring.md#theme-owned-shared-state)

## Context

A theme needs a few settings of its own, the active design tokens, a way for its
surfaces to agree with each other, and facts about where it is shown. Its page
is untrusted. It has no browser storage that Glint controls, no file access, and
its surfaces are separate pages that cannot reach each other.
[ADR 0014](0014-profile-scoped-package-consent.md) still governs consent; a typed
client method does not grant it.

## Proposed decision

Optional operations of bridge version 1. An older host answers `unsupported`,
and the SDK does not make up a local replacement.

| Operation | Parameters | Result |
| --- | --- | --- |
| `theme.storage.get` | A key | A setting, or `null` when nothing is stored |
| `theme.storage.set` | A key and a setting | `null` once it is stored |
| `theme.context.get` | None | Platform, scale, bounds, reduced motion, locale, and the capabilities the user granted that are usable |
| `theme.tokens.get` | None | The active color scheme, and every semantic token with the defaults filled in |
| `theme.channel.publish` | A channel and a setting | `null` once the core has passed it on |
| `theme.channel.subscribe` | A channel | The last setting or `null`, then each new one |

Keys and channel names have 1 to 64 ASCII letters, digits, underscores and
hyphens and start with a letter. A setting is a boolean, a finite number or a
string of up to 1024 UTF-16 code units. A package has at most 128 keys and 32
channels.

No request names a package. The host binds a page to one installed release when it
creates the page, and that decides everything:

- **Storage** belongs to the package identity (kind, ID and origin,
  [ADR 0006](0006-package-identity-and-origin-collisions.md)), so an update keeps
  its settings and a package with the same ID from elsewhere gets its own. It is a
  table in Glint's database and goes when the last release is removed.
- **Channels** connect the surfaces of the same release in the same core. They
  live in memory; the last value of each is kept until the core stops.
- **Tokens and context** are read-only copies. `grants` tells a theme what it was
  allowed. It cannot widen it, and each call is checked again.

## Consequences

`glint_renderer::bridge` implements the host side without any window or webview, and the
native hosts only carry its text. Until such a host exists, no installed theme can
store anything. Status stays Proposed until one has run it.

## Alternatives considered

- Browser storage: it is per origin, unbounded for our purpose, invisible to
  Glint and differs between engines.
- A package ID in the request: the page would say who it is. The host knows.
- A shared worker or `BroadcastChannel` between surfaces: the CSP forbids workers,
  and engines disagree on custom schemes.

## Migration notes

The context gained `grants`, which every host has to send. No host had shipped.
