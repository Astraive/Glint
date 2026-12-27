# Profile and profile lock formats

Status: **proposed** (SCH-006). This page records the `profile.json` v1 and
`profile.lock` v1 rules implemented by `crates/glint-schema`
(`src/profile.rs`, tests in `tests/profile.rs`, fixtures in
[`tests/profile-fixtures/`](../../tests/profile-fixtures/README.md)). The JSON
Schemas are [`schemas/glint-profile-v1.schema.json`](../../schemas/glint-profile-v1.schema.json)
and [`schemas/glint-profile-lock-v1.schema.json`](../../schemas/glint-profile-lock-v1.schema.json).
Like the manifest format, both may change until stabilized by tests and an
ADR; the parser is authoritative where a schema disagrees.

Sources: [Profile example](../plan/04-themes/theme-composition-layout-and-variants.md#profile-example),
[Update conflicts](../plan/04-themes/theme-composition-layout-and-variants.md#update-conflicts)
and [Profile resolution / composition](../plan/02-architecture/renderer-and-state.md#profile-resolution--composition).
Release identity follows the *proposed* [ADR 0006](../adr/0006-package-identity-and-origin-collisions.md).

## Four distinct documents

| Document | Describes | Schema |
|---|---|---|
| `glint.json` | One self-contained package | `glint-theme-v1` |
| `profile.json` | The user's active composition | `glint-profile-v1` |
| `profile.lock` | The exact releases a profile resolves to | `glint-profile-lock-v1` |
| `config.toml` | The application ([application config](application-config.md)) | `glint-config-v1` |

None embeds another: a profile names themes by `id` and exact version; only
the lock records origin and digest.

## `profile.json`

| Field | Required | Rule |
|---|---|---|
| `schemaVersion` | yes | `1` |
| `id` | yes | Local profile id: dot-separated segments of `a-z`, `0-9` and inner hyphens, at most 128 characters. Accepts both `work-setup` (as named by `config.toml`) and `profile.custom-mix` (the plan example) |
| `name` | yes | Display text, at most 128 characters |
| `description` | no | Display text |
| `baseTheme` | no | `{ "id", "version" }`; absent means only the built-in default safe theme applies |
| `surfaces` | no | Surface ID (manifest surface rules, including `custom:<id>`) to `{ "theme", "version" }` |
| `wallpaper` | no | Exactly one of `{ "path" }` (private user file) or `{ "asset" }` (named asset of the base theme) |
| `layout` | no | Surface ID to a placement object (PRF-001): where the user puts that surface on every monitor. Same shape as under `monitors`, without `visible` |
| `monitors` | no | Monitor key, then surface ID, then a placement object. The placement shape is the surface/layout engine's (SRF) and is kept as raw JSON; with `layout`'s and `workspaces`' it is the only open object. A key is `primary`, `secondary` or [a monitor's own](#monitors-and-workspaces) |
| `workspaces` | no | Workspace number (`1` to `99`), then surface ID, then a placement object as under `monitors` (PRF-005). Numbers only: a workspace's name is the user's own words |
| `tokenOverrides` | no | Token name (dot-separated segments starting with a letter) to a string or number |

Decisions where the plan is silent:

- **Versions are exact**, never ranges: a profile selects one release.
- **One version per theme**: referencing the same theme at two versions
  (base and an override) is `GLINT_PROFILE_CONFLICTING_VERSIONS`, because a
  profile activates one version of each package.
- **Unknown fields are rejected** everywhere except placement objects.
  Profiles are written by Glint, and an ignored field could hide an override
  the user expects.

## Local-only values and export

`Profile::local_only_refs` lists values that must not leave the machine;
`Profile::without_local_only` returns the default export copy without them.

| Value | Why local-only |
|---|---|
| `wallpaper.path` | A private user file. The path is relative to the profile's own directory and follows the package-path rules, so it can never name an absolute path, a drive, a share or a parent directory, and never leaks a user name |
| Monitor keys other than `primary` and `secondary` | They name a physical display (stable OS or EDID-like keys) rather than a portable role |

An exporter copies an explicitly selected asset itself; nothing is exported
by default.

Glint ignores a `layout`, `monitors`, `workspaces` or `tokenOverrides` value it does not know
in the user's own file. An export leaves it out too (`portable_profile` in
`glint-package`), because such a value could be anything, a path included.

## `profile.lock`

```json
{
  "schemaVersion": 1,
  "profile": "profile.custom-mix",
  "packages": [
    {
      "kind": "theme",
      "id": "official.mono",
      "version": "1.0.0",
      "origin": "registry:https://registry.example/glint-library",
      "digest": "sha256:<64 lowercase hex digits>"
    }
  ]
}
```

- Every entry needs all five fields. **A lock entry without `digest` is
  rejected** (`GLINT_PROFILE_MISSING_FIELD` at `/packages/<n>/digest`).
- `origin` must be in the canonical form of ADR 0006 and never contains
  credentials; a parsable but non-canonical spelling is refused, because
  locks are machine-written.
- A (`kind`, `id`) appears at most once (`GLINT_PROFILE_DUPLICATE_PACKAGE`).
- No branch names, ranges or timestamps: a moving Git branch cannot change
  what a locked profile loads.

`verify_profile_lock(profile, lock)` reports every disagreement with a stable
code: `GLINT_PROFILE_LOCK_PROFILE_MISMATCH`, `..._UNLOCKED` (a referenced theme
is not pinned), `..._VERSION_MISMATCH` and `..._UNUSED` (a stale pin). Whether
each pinned release is installed with that origin and digest is the
installer's check (INS); `check_lock` in `glint-profiles` compares the lock with installed releases (see [Locking and fallback](#locking-and-fallback)).

## Composition and precedence

Status: **proposed** (PRF-001). `crates/glint-profiles` resolves a parsed
profile into a deterministic plan with `resolve(profile, themes,
default_theme, host)`. It is pure and OS-free: the caller (the daemon, the
only writer of profile state) loads each referenced release (`ThemeInput`:
`PackageRelease`, validated manifest, parsed `tokens.json`) and hands it in
through a `ThemeProvider` such as `ThemeSet`. The ticket proposed
`crates/glint-theme/src/resolve.rs`; the resolver lives in its own crate
because it consumes `glint-schema` and `glint-surfaces` and nothing else.

Layers, lowest first. A later layer wins; each plan value records the layer
that won (`Layer`: `default`, `base-theme`, `surface-override`, `user`,
`monitor`, `host-restriction`):

| # | Layer | Contributes |
|---|---|---|
| 1 | Default | The bundled default theme (`official.default`): tokens, its surfaces, its `wallpaper` asset |
| 2 | Base theme | Its tokens (the whole palette, registry-complete), its surfaces and its `wallpaper` asset |
| 3 | Surface override | Only the named surface's definition, from the named release. Never its tokens, wallpaper or other surfaces |
| 4 | User | `layout` (placement keys laid over the surface's own `placement`, validated by `glint-surfaces`), `tokenOverrides` (validated with `glint_schema::validate_token_value` against the closed registry) and the `wallpaper` choice |
| 5 | Monitor | Per monitor and surface: `visible` (boolean) and placement keys laid over the theme's own `placement` and the user's `layout`, then validated by `glint-surfaces` with the theme's `behavior`. After that the same per workspace, where the host offers `desktop.workspaces.read` |
| 6 | Host restriction | Reduced motion (`motion.duration.*` = `0ms`), contrast safety and capability enforcement. Always wins |

Rules where the plan is silent:

- **Surfaces in the plan** are the union of the default theme's, the base
  theme's and the profile's `surfaces` keys. For each, the highest usable
  layer wins: an override theme that is unavailable, does not declare the
  surface or declares an invalid one is reported and the base theme, then the
  default theme, applies. The default theme's own widgets (`custom:` surfaces)
  are only there while it is the theme in use, and a surface that it would fill
  in but that the system cannot show is not reported as missing.
- **No import.** A surface's entrypoint is always a path inside the release
  that declares it. Naming a theme in an override never pulls code, tokens,
  assets or other surfaces from it; this is not a cascade over native apps.
- **Tokens are profile-wide.** Override themes supply implementations, not
  palettes, so one coherent palette keeps its contrast guarantees. A base
  theme without a `tokens` file keeps the default palette. Per-surface token
  scopes (the plan's "surfaces that opt into those tokens") do not exist in
  v1.
- **Colour scheme.** The host's preference if the token source defines it,
  otherwise the source's default (dark when defined), reported as
  `GLINT_RESOLVE_SCHEME_UNAVAILABLE`. A colour override applies to the
  resolved scheme.
- **Layout.** `layout` moves or resizes a surface wherever it comes from; it
  cannot show one the host blocks or add one no theme provides. The result is
  what the shell is given to present. `placementLayer: "user"` in the plan
  marks it.
- **Another edge or kind.** A layer that sets `anchor` or `kind` takes the sizes
  of the layers below with it only as far as they still mean something: a panel
  moved from the top to the left leaves its `height` behind. A size in the same
  layer that does not fit stays an error.
- **Contrast safety.** After user overrides, every `CONTRAST_REQUIREMENTS`
  pair is re-checked; overrides in a failing (or translucent) pair are
  reverted to the theme value with `GLINT_RESOLVE_TOKEN_LOW_CONTRAST` until
  every pair passes. Theme values passed `parse_tokens`, so the result always
  meets the contrast contract.
- **Capability enforcement.** A surface whose required capability is in
  `HostEnvironment::unusable_capabilities` is `blocked`; no user or monitor
  override can show it.
- **Wallpaper.** User file, then the chosen base-theme asset, then the base
  theme's `wallpaper` asset, then the default theme's.
- **Determinism.** Every map is ordered; diagnostics come in a fixed order
  (base theme, surfaces with their layout, tokens, wallpaper, monitors,
  workspaces, host restrictions).
  `ResolvedPlan::to_json` is the stable JSON shape used by the golden
  fixtures in `crates/glint-profiles/tests/fixtures/`.

The resolver never fails: whatever it cannot honour is a `Diagnostic` with a
stable code, a severity (`error`: something asked for is not applied;
`warning`: part of the profile ignored or replaced; `info`: a restriction
working as intended), a JSON Pointer into `profile.json` (`""` when the
default theme itself is at fault) and the surface concerned.

| Code | Severity | Meaning |
|---|---|---|
| `GLINT_RESOLVE_THEME_UNAVAILABLE` | error | A referenced release is missing or corrupt; its layer is skipped |
| `GLINT_RESOLVE_THEME_MISMATCH` | error | The provider returned another id or version; treated as unavailable |
| `GLINT_RESOLVE_SURFACE_NOT_PROVIDED` | error | The override theme does not declare the surface |
| `GLINT_RESOLVE_SURFACE_INVALID` | error | A theme's surface fails `glint-surfaces` validation |
| `GLINT_RESOLVE_SURFACE_UNRESOLVED` | error | No layer provides a surface the profile names |
| `GLINT_RESOLVE_TOKENS_UNAVAILABLE` | error | Neither the base nor the default theme has tokens |
| `GLINT_RESOLVE_SURFACE_BLOCKED` | warning | A required capability is unusable on this host |
| `GLINT_RESOLVE_TOKEN_UNKNOWN` | warning | Override names a token outside the registry |
| `GLINT_RESOLVE_TOKEN_BRAND_NAME` | warning | Override uses a brand constant as a name |
| `GLINT_RESOLVE_TOKEN_INVALID_VALUE` | warning | Override value does not match the token grammar |
| `GLINT_RESOLVE_TOKEN_LOW_CONTRAST` | warning | Override reverted to keep a contrast requirement |
| `GLINT_RESOLVE_LAYOUT_SURFACE_UNKNOWN` | warning | Layout for a surface not in the plan |
| `GLINT_RESOLVE_LAYOUT_INVALID` | warning | The layout gives an invalid placement; the theme's own applies |
| `GLINT_RESOLVE_MONITOR_SURFACE_UNKNOWN` | warning | Monitor override for a surface not in the plan |
| `GLINT_RESOLVE_MONITOR_OVERRIDE_INVALID` | warning | Malformed `visible` or an invalid resulting placement |
| `GLINT_RESOLVE_WORKSPACE_SURFACE_UNKNOWN` | warning | Workspace override for a surface not in the plan |
| `GLINT_RESOLVE_WORKSPACE_OVERRIDE_INVALID` | warning | Malformed `visible` or an invalid resulting placement |
| `GLINT_RESOLVE_WORKSPACES_UNAVAILABLE` | info | The host does not offer `desktop.workspaces.read`, so no workspace override applies |
| `GLINT_RESOLVE_WALLPAPER_ASSET_MISSING` | warning | The chosen asset is not in the base theme |
| `GLINT_RESOLVE_FALLBACK_TO_BASE` | warning | A surface fell back from its override theme to the base theme (PRF-002) |
| `GLINT_RESOLVE_FALLBACK_TO_DEFAULT` | warning | A surface, or the tokens and wallpaper, fell back to the default theme (PRF-002) |
| `GLINT_RESOLVE_SCHEME_UNAVAILABLE` | info | The host's colour scheme is not offered |
| `GLINT_RESOLVE_OVERRIDE_RESTRICTED` | info | A user override was superseded by a host restriction |

The daemon resolves the active profile this way at boot and after every
change (COR-011, `crates/glint-daemon/src/resolution.rs`): installed releases
become `ThemeInput`s, the capability snapshot the `HostEnvironment`. Not
covered: safe areas are the surface host's (SRF-003); the resolved tokens and
wallpaper are computed but no renderer consumes them yet; widget instances
and layouts are not in the v1 profile.

### Monitors and workspaces

Status: **proposed** (PRF-005). The shell decides for every surface which of the
connected monitors it is on (`SurfacePlaces::on` in
`crates/glint-surfaces/src/monitors.rs`), each time the host reports its monitors
or its workspace (`DesktopContext`). No coordinate is stored: the rectangle comes
from the monitors that are there now ([logical geometry](surfaces.md#logical-geometry-srf-003)).

- **A monitor's own key** is `display-` and 16 hex digits: a hash of what the
  monitor says about itself (maker, model and serial number, from its EDID). It is
  the same at another socket, after a restart and beside other monitors, and it
  names neither maker nor serial number. Two monitors that say the same get `-2`,
  `-3` in the order of their connectors. One that says nothing is known by its
  connector (`output-...`), so it can only be found again there. These keys never
  leave the computer in an export.
- **Which one applies.** A monitor's own key wins over `primary` or `secondary`.
  The secondary monitor is the first other one in the order of the keys.
- **Where a surface is.** On the monitors its `monitor` target names, and on every
  connected one that has an entry for it, except where that says
  `"visible": false`.
- **A monitor that is not connected** keeps its entry. A surface that would be on
  no monitor because of that is on the primary one, with the place it has in that
  entry, fitted to the primary one. It goes back when the monitor does. One that is
  shown elsewhere is not shown twice.
- **Workspaces.** The entry for the workspace in use wins over the monitors':
  `"visible": false` hides the surface on all of them, and a place counts on every
  monitor that has the surface. Without `desktop.workspaces.read` no entry
  applies, whatever the host says.
- **No primary monitor**, or two with one key: the surface is hidden and the core
  reports it as unavailable, until the host reports usable monitors.

The manager's layout editor offers every connected monitor by its own key where
the system tells it apart. That is Windows now (`display_identity` in
`glint-windows`, from the EDID in the registry). No adapter offers
`desktop.workspaces.read`, and the Windows host does not place single
monitors by these keys yet, so the rest is
tested over synthetic monitors and the in-memory host: `cargo test -p
glint-profiles --test monitors`, and `--test monitors` in `glint-surfaces` and
`glint-shell`, and `cargo test -p glint-core --test monitor_profiles`.

`glint profile create` and `set-surface`, and the manager's Customize page,
write these documents (PRF-004, `crates/glint-daemon/src/profiles.rs`). They
change the base theme and the per-surface `surfaces` entries only; the layout,
token overrides, the wallpaper, monitors and workspaces in a profile are kept as they
are.

An approved theme update (INS-008) locks every profile that names the old release
to the new one, in one transaction. Before it is approved, the core resolves each
of them a second time as if the new release were installed, and `compare`
(`crates/glint-profiles/src/compare.rs`, PRF-007) says for every surface whether it
is unchanged, updated, `replaced` because the new release no longer has it,
added or removed. Nothing is written for that.

## Editing a profile

The manager's Customize page edits `profile.json` itself (MGR-007, MGR-008).

- `profile-inspect` answers with the document, the resolved plan (the JSON above)
  and the diagnostics. With an edited `document` it says what that would give,
  through the same resolver, lock and capability rules as an activation, and
  stores nothing.
- `profile-save` takes the whole new document and the `revision` it was made from.
  When the profile was changed meanwhile it is refused, and nothing changes. The
  active profile is applied as one transaction (COR-006): when a surface cannot
  open or a permission is missing, the profile stays as it was.

Whatever the resolver does not honour, such as a colour that would make text
unreadable, stays a finding with its JSON Pointer, so the page shows it beside the
control before anything is applied.

## Locking and fallback

Status: **proposed** (PRF-002). The ticket proposed
`crates/glint-theme/src/lock.rs`; the code is `crates/glint-profiles/src/lock.rs`
next to the resolver, plus the writer in `glint-schema`.

- **Writing.** `ProfileLock::new(profile, packages)` sorts pins by package
  key and refuses duplicates; `ProfileLock::to_json_string()` writes the
  canonical text: fields in the order shown above (without `$schema`), two
  spaces, LF, final newline. `parse_profile_lock` reads it back to an equal
  lock and writing again is byte-identical.
- **Generating.** `generate_lock(profile, installed)` pins every referenced
  theme to the exact installed release (kind, id, version, origin, digest).
  The caller maps the installer's inventory to `PackageRelease`s. A reference
  with no installed release is `GLINT_LOCK_NOT_INSTALLED`; one with several
  (same id and version from different origins or digests) is
  `GLINT_LOCK_AMBIGUOUS`. Both point into `profile.json`, and no partial lock
  is returned.
- **Drift.** `check_lock(profile, lock, installed)` returns the
  `verify_profile_lock` problems (`GLINT_PROFILE_LOCK_*`) and, per pin whose
  exact release is not installed, `GLINT_LOCK_DIGEST_MISMATCH` (same origin,
  other bytes), `GLINT_LOCK_ORIGIN_MISMATCH` or `GLINT_LOCK_NOT_INSTALLED`,
  pointing into `profile.lock`.
- **Locked resolution.** `LockedThemes::new(&lock, &themes)` is a
  `ThemeProvider` that only hands out pinned releases. An unpinned theme
  (`unlocked`), another version (`lock-version-mismatch`), digest
  (`digest-mismatch`) or origin (`origin-mismatch`) is unavailable, so a
  moving source or an in-place reinstall never changes what a locked profile
  loads.

**Fallback.** When the layer the profile asks for cannot be used, each
affected surface falls back to the base theme, then the bundled default
theme, and is never silent: the surface records a `Fallback { requested,
theme, reason, to }` (also in `ResolvedPlan::to_json`) and the plan carries a
`GLINT_RESOLVE_FALLBACK_TO_BASE` or `GLINT_RESOLVE_FALLBACK_TO_DEFAULT`
warning after the root cause (`GLINT_RESOLVE_THEME_UNAVAILABLE`,
`..._SURFACE_NOT_PROVIDED` or `..._SURFACE_INVALID`). Reasons are the
unavailability reasons above plus `missing`, `corrupt`, `mismatch`,
`not-provided`, `invalid` and `capability-refused` (the release requires
something the host does not offer).

| Case | Result |
|---|---|
| Override theme missing, corrupt or drifted; base declares the surface | Base surface, `FALLBACK_TO_BASE` at `/surfaces/<id>` |
| Same, base does not declare it | Default surface, `FALLBACK_TO_DEFAULT` at `/surfaces/<id>` |
| Base theme unusable | Every surface not overridden resolves from the default with `FALLBACK_TO_DEFAULT` at `/baseTheme`, plus one for tokens and wallpaper (no surface) |
| No lower layer has the surface | `GLINT_RESOLVE_SURFACE_UNRESOLVED`; the surface is not shown |

Whether a store entry is corrupt is decided by the caller: the daemon runs
`Installer::verify` (the archive's digest, then every extracted file against
the archive) and marks a damaged release unusable (`ThemeSet::mark_corrupt`).
The bundled default theme's own integrity is `ensure_bundled`'s job. The pins
are mirrored into `install_locks`, so the installer refuses to remove a
pinned release.

## Files, activation and boot

Every activation writes `profile.json` and `profile.lock` into
`<config>/profiles/<profile id>/` (COR-011, `crates/glint-installer/src/profile.rs`).

- **Committed copy.** The exact text of both documents is stored in the state
  database in the transaction that activates the profile. That copy is the
  last known-good profile. The files are written right after the commit. The
  activation stands whether or not that works: a file that cannot be written
  is reported as a warning and written the next time the installer opens.
- **`profile.json` is yours.** A valid edit is honoured at the next boot, as
  far as the lock allows: a theme the lock does not pin is reported
  (`GLINT_PROFILE_LOCK_*`) and falls back. For a missing or invalid file the
  last known-good profile applies, with a finding.
- **Glint never discards a `profile.json` it did not write.** An activation
  starts from the file, also when the database knows nothing about the profile
  (restored dotfiles, a recreated database). When the new content differs, the
  old file is kept beside it as `profile.json.kept-<n>`, never replacing an
  earlier copy, and a warning names it. An edit made while an activation waits
  for approval is not part of what was approved, so it is kept the same way
  and not applied.
- **`profile.lock` is Glint's.** Only the committed lock is used, so editing
  the file cannot make another release load.
- **Locking happens on activation only.** Applying a profile, or
  `glint theme use ID`, pins the installed releases. Boot never changes a pin.
  When a lock has drifted and every theme is installed in another build, boot
  offers a migration (`GLINT_CORE_WARN_LOCK_MIGRATION_OFFERED`); activating
  the profile again accepts it, and `GLINT_CORE_WARN_LOCK_REPINNED` names what
  changed. A pin whose release is gone, with no replacement, is kept.
- **Safe mode** (`safe-mode`) ignores the files and works when they cannot be
  written. The ID is reserved: no other profile may use it.

| Finding | Meaning |
|---|---|
| `GLINT_PROFILE_FILE_MISSING` | `profile.json` is missing; the last known-good profile applies |
| `GLINT_PROFILE_FILE_REJECTED` | `profile.json` cannot be read or is invalid; the last known-good profile applies |
| `GLINT_PROFILE_LOCK_FILE_IGNORED` | `profile.lock` is missing or was changed outside Glint; the committed lock applies |
| `GLINT_PROFILE_FILES_NOT_WRITTEN` | The files of the last activation could not be written yet; the activation applies |
| `GLINT_PROFILE_FILE_IGNORED` | `profile.json` was changed after such an activation; it is not used and will be kept as `profile.json.kept-<n>` |
| `GLINT_DAEMON_WARN_TOKENS_INVALID` | A theme's token file does not parse; the default palette applies |

## Resolution diagnostics

For every surface the daemon reports why it is what it is (PRF-003,
`glint_profiles::inspect`): in `ThemeSelection::resolution`, in the IPC
snapshot's `theme.resolution`, in `glint status` and in
`glint doctor --json` (`data.theme.presented.resolution`).

| Field | Content |
|---|---|
| `surface` | Surface ID |
| `source` | The base or default release that supplies it when no override does, `id@version`; `null` when neither declares it |
| `override` | The override release the profile names for it, or `null`. It supplies the surface unless `fallback` is set |
| `host` | The host mechanism: the capability adapter's name, with its scope when it reports one (`windows.appbar`) |
| `capability` | State of the capability the surface requires: `supported`, `read-only`, `experimental`, `permission-required` or the code that makes it unusable, such as `unknown-capability` when the host does not advertise it |
| `permissions` | The other capabilities the supplying release declares, each `{ id, granted }` for exactly that release in this profile |
| `fallback` | `{ from, reason, to }` when the surface does not come from the release asked for, or `null`; `to` is `null` when it is not shown |

## Profile packages

`glint profile export` writes a profile for somebody else (PRF-006) as a
`.glint` archive with `kind: "profile"`. *Proposed* v1 format; writer and reader:
[`glint-package` `profile.rs`](../../crates/glint-package/src/profile.rs).

| File | Content |
|---|---|
| `glint.json` | `schemaVersion: 1`, `kind: "profile"`, and the profile's `id` and `name`; no other field |
| `profile.json` | The profile without its [local-only values and values Glint does not know](#local-only-values-and-export); a package that has one is refused |
| `profile.lock` | The exact release of every theme the profile uses |
| `themes/<sha256>.glint` | Only for an embedded theme: the archive of that release, byte for byte, so its author, license and notices stay with it |

No other file is allowed, and an embedded theme must be a release of the lock
with the digest its name says.

- **Themes are referenced by default.** The lock names them; a theme imported
  from a file has the origin `local`, without its path.
- **Embedding needs the user's yes to exactly the themes it copies**, and a
  license that lets anyone pass them on
  ([license policy](../legal/license-policy.md#themes-inside-profile-packages)).
  Otherwise the export is refused and nothing is written.
- The bundled default theme is part of Glint and is never embedded.

The archive is held to the archive rules of the theme reader and read back
before it is moved into place. It is not a theme: `glint theme import` refuses
it as `GLINT_MANIFEST_WRONG_KIND`. Importing a profile package is not part of
PRF-006 and does not exist yet.

## Error codes

All `GLINT_PROFILE_*` codes are listed by `ProfileErrorCode::ALL`. They share
the manifest's document rules (1 MiB limit, no duplicate keys, object root,
optional BOM) and point at the offending value with an RFC 6901 JSON Pointer.
