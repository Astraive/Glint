# `glint` CLI reference

Status: **proposed** (CLI-001, CLI-002, CLI-003, CLI-004, CLI-006, CLI-007, INS-005, INS-006). Command and flag names follow
[CLI and developer experience](../plan/06-engineering/cli-and-developer-experience.md#user-cli-proposed)
and stay proposed until this page marks them stable. The exit codes and the
JSON envelope below are the contract scripts may rely on; they only ever
grow, they are never renumbered or reused.

The binary lives in `apps/cli` (package `glint-cli`, binary `glint`). It is
thin: it parses arguments, calls the library crates and renders results.

## Global flags

| Flag | Meaning |
|---|---|
| `--json` | Print exactly one JSON document on stdout (see [JSON output](#json-output)); stderr stays empty. Accepted anywhere before `--`. |
| `--require-core` | Fail with exit 6 instead of working on the store directly when no Glint core runs (see [Routing through the core](#routing-through-the-core-cli-006)). It has no effect on a command that never works on the store without a core or needs none: `doctor`, `status`, `version` and `theme validate`. Accepted anywhere before `--`. |
| `-h`, `--help` | Help for the whole tree, a group (`glint theme --help`) or one command. `glint help [COMMAND...]` is the same. |
| `-V`, `--version` | Print the version. Same as `glint version`. |
| `--` | Everything after it is a positional argument, so paths may start with `-`. |

Options that take a value accept `--name VALUE`, `--name=VALUE` and, where
listed, `-n VALUE`. Boolean flags (`--include-sensitive`, `--yes`) take no
value; each may be given once. Arguments must be valid Unicode.

## Commands

"Not implemented" commands parse their arguments (a malformed call is still
a usage error, exit 2) and then fail with `unsupported` (exit 3) and code
`GLINT_CLI_NOT_IMPLEMENTED`. They never change anything and never report
success. `details.plannedIn` names the owning ticket.

| Command | Status | Planned in |
|---|---|---|
| `glint version` | implemented | - |
| `glint doctor [-o PATH] [--include-sensitive] [--yes]` | implemented (redacted by default) | - |
| `glint status [--include-sensitive] [--yes]` | implemented (redacted by default) | - |
| `glint safe-mode` | implemented | - |
| `glint recover` | implemented | - |
| `glint theme [--lines]` | implemented (terminal only) | - |
| `glint theme browse [--registry NAME] [--preview THEME]` | implemented | - |
| `glint theme search [--registry NAME] QUERY` | implemented | - |
| `glint theme info ID` | implemented | - |
| `glint theme install [--sha256 DIGEST] SOURCE` | implemented | - |
| `glint theme import PATH` | implemented | - |
| `glint theme use ID` | implemented (`ID` may be `default`) | - |
| `glint theme list` | implemented | - |
| `glint theme update --check [THEME]` | implemented | - |
| `glint theme update [--yes] [--allow PERMISSION[,PERMISSION]] THEME` | implemented | - |
| `glint theme update --undo THEME` | implemented | - |
| `glint theme export [-o PATH] ID` | implemented | - |
| `glint theme remove ID [--fallback]` | implemented | - |
| `glint theme revert` | implemented | - |
| `glint theme create [--template TEMPLATE] NAME` | implemented | - |
| `glint theme dev [--platform PLATFORM] [--monitors LIST] [PATH]` | implemented | - |
| `glint theme preview [--platform PLATFORM] [--monitors LIST] [--compare PATH] [PATH]` | implemented | - |
| `glint theme build [PATH]` | implemented (needs Node.js) | - |
| `glint theme validate [PATH] [--strict]` | implemented | - |
| `glint theme pack [-o PATH] [PATH]` | implemented | - |
| `glint profile list` | implemented | - |
| `glint profile create [--theme THEME] ID` | implemented | - |
| `glint profile set-surface [--clear] ID SURFACE [THEME]` | implemented | - |
| `glint profile use ID` | implemented | - |
| `glint profile export [--embed-themes [--yes]] [-o PATH] ID` | implemented | - |
| `glint registry list` | implemented | - |
| `glint registry add NAME URL` | implemented | - |
| `glint registry sync [NAME]` | implemented | - |
| `glint permissions list` | implemented | - |
| `glint permissions revoke [--profile PROFILE] THEME PERMISSION` | implemented | - |

### Interactive mode

Only the bare `glint theme` command is interactive (CLI-007), and only when
both stdin and stdout are terminals and `--json` is absent. Otherwise it is a
usage error (exit 2, `GLINT_CLI_MISSING_SUBCOMMAND`), before anything is read
from stdin, so scripts never block on a prompt.

On a terminal it lists the installed themes, and the default theme that comes
with Glint, with the active one marked by the word "active". Up and Down (or
`k` and `j`), Home and End move, Enter uses the theme exactly as `glint theme
use` does, Esc (or `q`) leaves and changes nothing. With `--lines`, or when
`TERM` is `dumb`, nothing on the screen moves: the themes are printed once
with numbers, for a screen reader, and the answer is a number and Enter; Enter
alone changes nothing. No state is shown by colour in either mode.

### Path arguments (SRC-002)

`theme import PATH` and `theme validate PATH` read `PATH` with the grammar of
theme sources (`glint_sources::parse_theme_source`), so a pasted source is
never mistaken for a file:

| `PATH` | Result |
|---|---|
| `./a.glint`, `/themes/a.glint`, `C:\themes\a.glint`, `a.glint`, `themes/a` | That file or directory. A plain name needs no `./` here |
| `~/a.glint`, `~\a.glint` | Below the home directory, also where the shell does not expand `~` |
| `file:`, `http:`, `ssh:`, `ext::`, `javascript:`, `user@host:path`, a URL with credentials | Usage error (exit 2) with the `GLINT_SOURCE_URL_*` code |
| `\\server\share`, `//server/share`, `\\?\` and other network or device paths | Usage error (exit 2, `GLINT_SOURCE_URL_NETWORK_PATH`), before Windows could sign in to the server. Copy the file first |
| `https://host/repo.git`, `https://host/a.glint` | `GLINT_SOURCE_UNSUPPORTED` (exit 3): these commands fetch nothing; `glint theme install` does |

### Registries and downloads (CLI-005)

These commands use the network, through the CLI itself and never through the
core. How a [registry](../architecture/registries.md) is read, cached and told
from a theme is described there, and so are [themes from Git](../architecture/git-sources.md).
No account is ever needed, and nothing asks for a sign-in; only a private Git
server gets the one that the system's credential manager already has. With
`network.offline = true` in `config.toml` nobody is asked for anything. The first of `HTTPS_PROXY`, `ALL_PROXY` and `HTTP_PROXY` that is set names an
HTTP proxy, which is used for every host that `NO_PROXY` does not name. A SOCKS
proxy is not supported: the commands then fail (`GLINT_SOURCE_PROXY_UNUSABLE` or
`GLINT_REGISTRY_PROXY_UNUSABLE`, exit 10) and send nothing.

| Command | Does | `data` |
|---|---|---|
| `glint registry list` | Every configured registry and what is cached of it. Uses no network | `registryList` |
| `glint registry add NAME URL` | Reads the index of the Git repository `URL` (`https://host/repository.git`, optionally `#ref` or `#ref:directory`) and adds it to `config.toml`. A repository that is a theme, has no index or cannot be read is not added | `registryAdd` |
| `glint registry sync [NAME]` | Asks for the current index of one or all registries. When one fails the others are still synced, and the command fails with `details.registries` | `registrySync` |
| `glint theme browse`, `glint theme search QUERY` | The newest version of every listed theme, or those whose name or ID has every word of `QUERY`. A registry that cannot be reached is listed from the cache and named in `problems`; with nothing to list the command fails | `themeBrowse` |
| `glint theme browse --preview THEME` | Downloads the preview image of `REGISTRY/ID`, unless it is cached, and prints where it is | `themePreview` |
| `glint theme install SOURCE` | Downloads the theme that `REGISTRY/ID[@VERSION]`, an `https` link to a `.glint` or a Git repository (`URL.git`, optionally `#ref` or `#ref:directory`) names, checks its SHA-256 before unpacking (the registry's, or `--sha256` for a link; from Git the commit is pinned and recorded) and installs it like `glint theme import`, with its origin. A link's query, for example a token, is used for the download and never stored or shown. It is not activated | `themeImport` |
| `glint theme update --check [THEME]` | Asks the source of every installed theme, or of one, and nobody else, whether it has a newer version, and names the permissions that version adds or drops. Of a theme with several versions it looks at the newest one that a profile uses. Installs and changes nothing. When a source cannot be asked the others still are, and the command fails with `details.themes` | `themeUpdateCheck` |
| `glint theme update THEME` | Downloads the newer version, shows [what it changes](#updating-a-theme-ins-008) and makes the change after a yes | `themeUpdate` |
| `glint theme update --undo THEME` | Goes back to the version that the last update replaced; asks when that version had a permission the newer one does not ask for | `themeUpdate` |

`ID` may be the last part of a package ID when only one package of the registry
ends with it: `official/mono` for `official.mono`.

Without a network the error is `GLINT_REGISTRY_OFFLINE` or
`GLINT_SOURCE_OFFLINE`, exit 10. Installed themes and every other command keep
working.

### Updating a theme (INS-008)

Nothing is updated on its own: `theme.auto_update` is off, and no code reads it
yet. `glint theme update THEME` asks only the source the theme came from
([ADR 0006](../adr/0006-package-identity-and-origin-collisions.md)): the index
of its registry, its link, or its Git repository, whose commit is compared with
the pinned one. A branch that moved without a higher version is no update
(`state: changed`). A theme from a file has no source:
`GLINT_CLI_NO_UPDATE_SOURCE`, exit 7.

The newer version is downloaded, staged and read like any package, and compared
with the installed one. Before anything changes the command says:

- which permissions are new, or are required now, which ones you allowed before
  and it still asks for, and which ones it no longer needs;
- what this computer lacks of what it asks for;
- for every profile that uses the theme, each surface before and after
  (PRF-007). A surface that the new version no longer has comes from the
  profile's base theme or the default theme then, and is `replaced`.

On a terminal it then asks. With `--json` or without a terminal it needs `--yes`
(`GLINT_CLI_CONFIRMATION_REQUIRED`, exit 2), and every new permission needs its
own `--allow` (`GLINT_DAEMON_PERMISSION_NOT_APPROVED`, exit 5, with
`details.permissions`). Both errors have the comparison in `details.update`.

After the yes the new version is installed beside the old one, whose files never
change. It gets the approved permissions: a new one in every profile that uses
the theme, one that was allowed before only where it was allowed. Those profiles
are locked to it in one transaction, together with what the running core shows.
If a step fails or is interrupted, every profile still has the old version.

A version that this computer cannot run is refused when a profile uses the theme,
the active one or not (`GLINT_DAEMON_THEME_INCOMPATIBLE`).

The old version stays installed. `--undo` puts it back in the profiles that the
last update changed; the newer one stays installed too. Two profiles that came to
the newer version from different ones each go back to their own, one `--undo`
after the other. It works until one of the two versions is removed
(`GLINT_DAEMON_NO_EARLIER_RELEASE`, exit 7).

Going back never switches a permission on without saying so. What you allowed
both versions stays allowed. What you took back from the newer one with
`glint permissions revoke` stays off. What the old version was allowed and the
newer one did not ask for is listed (`permissions.restored`), and `--undo` asks
about it like an update does: `--yes` alone goes back and leaves it off, `--allow`
allows it again. With nothing to ask, `--undo` asks nothing. `glint theme revert`
cannot ask: when it would switch such a permission on, it is refused with
`GLINT_DAEMON_PERMISSION_NOT_APPROVED`.

### Theme state commands (CLI-002, CLI-006)

`theme import`, `list`, `export`, `remove`, `use`, `safe-mode` and `recover` work on
Glint's own state: the content-addressed store, the state database and the
active-theme record under the Glint home (`GLINT_HOME` when set, otherwise
the OS directories; see `glint-storage`). They never change a native OS
setting and never run a package script.

While a Glint core runs it is the single writer of that state (it holds the
installer lock), so these commands go through it (see
[Routing through the core](#routing-through-the-core-cli-006)). With no core
running they open the installer themselves, which takes the exclusive
installer lock and first recovers interrupted operations and a corrupt
database. Both paths run the same installer operations and print the same
`data`, apart from `route`.

### Routing through the core (CLI-006)

Before touching state, a theme state command looks for a running core: it
reads the endpoint record `<data>/ipc.endpoint`, connects with the typed IPC
client (`glint-ipc`, API version 1, the same API the manager uses) and
probes the per-user single-instance lock. The decision never silently
diverges and never mutates behind a running core:

| Endpoint record | Connect | Instance lock | Route |
|---|---|---|---|
| present | ok | - | `daemon`: the core runs the operation on its own installer |
| present | nothing listens (stale record after a crash) | free | `offline`, or exit 6 with `--require-core` |
| present | nothing listens | held | exit 6 |
| absent or unusable | - | free | `offline`, or exit 6 with `--require-core` |
| absent or unusable | - | held (a core that is booting or not serving IPC) | exit 6, `GLINT_CLI_DAEMON_UNAVAILABLE` |
| - | no answer in time | - | exit 8, `GLINT_IPC_TIMEOUT` |
| - | access refused | - | exit 5, `GLINT_IPC_PERMISSION_DENIED` |
| - | busy, incompatible version, shutting down | - | exit 6 with the `GLINT_IPC_*` code |

**No core at all.** Themes can be imported, used and exported without a core
(CLI-002), so by default a missing core is no error: the command works on the
store directly, exits 0 and says so, with `route: offline` in JSON and a last
line in the text output. A script that needs the running core gives
`--require-core`: a missing core is then exit 6
(`GLINT_CLI_DAEMON_UNAVAILABLE`), and the store is not even opened.

A core that starts between the decision and the offline installer opening
is also exit 6 (`GLINT_CLI_DAEMON_UNAVAILABLE`, `details.installCode:
GLINT_INSTALL_BUSY`), so a CLI never reports the lock as a plain failure.
Every result reports where it ran: `data.route` (`daemon` or `offline`) on
success, `error.details.route` on failure. A failure before a route was taken,
like the one of `--require-core`, has no `route`.

The IPC requests are `theme-list`, `theme-import`, `theme-use`,
`theme-remove`, `theme-export`, `profile-export`, `theme-review`, `theme-revert`, `theme-update`, `safe-mode`,
`recover-apply` and the `profile-*` and `permission-*` requests. Paths are made absolute
against the CLI's working directory before they are sent (the core's working
directory differs). `theme export` without `-o` asks the core to write a
temporary file in the working directory and renames it to
`./<id>-<version>.glint`. A failed operation keeps the component's code in
`error.code` (`GLINT_INSTALL_*`, `GLINT_IDENTITY_*`, `GLINT_PACKAGE_*`,
`GLINT_SOURCE_*`, ...) with the same exit codes as offline, plus
`details.ipcCode: GLINT_IPC_OPERATION_FAILED`. A core that does not perform
operations (`GLINT_IPC_UNKNOWN_REQUEST`, `GLINT_IPC_OPERATION_UNSUPPORTED`)
is exit 3.

Deadlines: 5 s for the handshake and `theme list`, 90 s for operations (the
core gives up after 60 s and answers `GLINT_IPC_TIMEOUT` itself).
`GLINT_IPC_TIMEOUT_MS` overrides every deadline in milliseconds. A timed-out
operation may still complete in the core; run `glint theme list` to see the
outcome.

`theme validate` never routes: it only reads the given package through the
libraries.

**Theme IDs.** `ID` is a package ID (`dev.example.midnight`), `ID@VERSION`,
a digest (64 hex digits, optionally `sha256:`-prefixed) or `default` for the
bundled default theme (`official.default`). An ID with several installed
versions is `GLINT_INSTALL_AMBIGUOUS` (exit 2) with `details.candidates`; an
unknown one is `GLINT_INSTALL_NOT_INSTALLED` (exit 7).

**Activation checks.** The running core checks the requested theme against
the capabilities it discovered. Offline, no capability is assumed available.
If a required capability is unusable, `GLINT_DAEMON_THEME_INCOMPATIBLE`
(exit 13, or 5 when the system refuses all of what is missing) keeps the active profile, digest and revision unchanged; `details.refusal`
contains bounded capability IDs, roles, statuses and stable reason codes
(such as `permission-required`), not raw adapter details. Human-readable
`theme import` reports the same requirements as advice: the package may
still be installed, and the active theme stays unchanged. Human-readable
activation reports degraded optional capabilities. The CLI v1 JSON success
shapes have no warnings field and stay unchanged. None of these checks
grants OS permission.

**Bundled default theme.** The binary embeds `themes/default` as a `.glint`
archive packed at build time by `apps/cli/build.rs` with the deterministic
`glint-package` writer (a unit test checks the embedded bytes equal a fresh
pack). `theme use default` and `safe-mode` install it from those bytes when
it is missing and repair its store entry when it is damaged, so they work on
an empty store, a damaged entry and a recovered database. Its ID is
reserved: importing another package named `official.default` is
`GLINT_INSTALL_RESERVED_ID` (exit 14); re-importing the exported default
theme is a no-op.

| Command | Does | `data` shape (`$defs/data/...`) |
|---|---|---|
| `glint theme import PATH` | Stages a `.glint` (or a theme directory, packed deterministically) through the strict reader and installs it **without activating**. A rejected package changes nothing: the inventory and the active theme are kept and staging is cleaned. Importing an installed digest is a no-op (`alreadyInstalled: true`), unless its stored files are damaged or missing: they are replaced (`alreadyInstalled: false`), and profiles that use the release keep it | `themeImport` |
| `glint theme list` | Every installed release (sorted by ID, version, digest) and the active profile | `themeList` |
| `glint theme export [-o PATH] ID` | Writes the release to `PATH` (default `./<id>-<version>.glint`) without local data (PKG-005): the archive it was installed from, byte for byte, whichever ZIP tool wrote it; no provenance, local paths, profiles or grants. Re-importing it yields the same digest and changes nothing (`canonical` is always `true`) | `themeExport` |
| `glint theme remove ID` | Removes a release no profile uses; one in use is `GLINT_INSTALL_IN_USE` (exit 14) with `details.profiles`. `--fallback` removes it anyway: first, profiles that have it as their base theme get the default theme, and surfaces that came from it go back to the profile's own base theme (`movedProfiles` names all of them; also in the error `details` when the removal then fails). A release pinned in the manager is `GLINT_INSTALL_PINNED` either way | `themeRemove` |
| `glint theme use ID` | Makes the release the base theme of the active profile, or of the `default` profile when none is active or safe mode is on | `themeActivation` |
| `glint theme info ID` | What an installed theme is and asks for, as the manager shows it before a theme is used: publisher (not verified), origin, version, signing, systems, surfaces, and every permission with its reason and whether it is granted in the profile a theme change applies to | `themeInfo` |
| `glint theme revert` | Goes back to the theme that was active before, in the profile it was active in; that profile's surfaces stay as they are now. A second `revert` comes back. Also leaves safe mode. `GLINT_INSTALL_NO_PREVIOUS_THEME` (exit 7) when there is none, `GLINT_INSTALL_NOT_INSTALLED` (exit 7) when it was removed since, `GLINT_DAEMON_PERMISSION_NOT_APPROVED` (exit 5) when it is another version of the present theme that would [get a permission back](#updating-a-theme-ins-008); nothing changes then | `themeActivation` |
| `glint permissions list` | Every permission granted to an installed release, by profile. Only `glint theme update` asks for consent in this version | `permissionGrants` |
| `glint permissions revoke THEME PERMISSION` | Takes that permission back from the release in `PROFILE` (default: the profile a theme change applies to). It counts at once, also in the running core; the theme and every other permission stay. `revoked: false` when it was not granted | `permissionRevoke` |
| `glint safe-mode` | Activates the bundled default theme in the separate `safe-mode` profile; other profiles keep their themes. Always works: a database that a newer Glint wrote or that cannot be migrated is kept, unchanged, next to a new one, and `databaseReplaced` (`reason`, `keptAs`) and the text output say where. They also name package entries that this version cannot read, which are moved next to the old database (`keptEntries`), and the settings that an interrupted change in the old database may have touched (`interruptedChange`). A cause that can go away (a full disk, a read-only or busy file) is an error instead | `themeActivation` |
| `glint recover` | Undoes a theme change that a crash interrupted (INS-005): restores the native settings it had changed and lets themes be changed again. `recovered: false` when there is nothing to undo. If a setting cannot be restored, the command names it in `details.notRestored` (`adapter`, `setting`, `reason`) and exits 18; the interrupted change is over then too. A running core offers this in a `GLINT_CORE_WARN_PENDING_APPLY` warning and `glint doctor` in its `recovery` check. No native adapter exists yet, so no change can reach a native setting today | `applyRecovery` |

| `glint profile list` | Every profile with its base theme, the surfaces that come from another theme, and the exact releases it is locked to | `profileList` |
| `glint profile create ID` | Creates a profile with `THEME` (or the bundled default theme) as its base theme and locks it. It does not become active. A profile that exists is never replaced (`GLINT_INSTALL_PROFILE_EXISTS`, exit 2) | `profileChange` |
| `glint profile set-surface ID SURFACE THEME` | Takes that one surface from `THEME`, which must have it, and locks the profile again; everything else in it stays. `--clear` in place of `THEME` gives the surface back to the base theme. The active profile changes in one step with what is shown, or not at all. A `profile.json` you edited is kept beside the new one, and `warnings` says where | `profileChange` |
| `glint profile use ID` | Activates the profile, locked to what is installed now. An unknown one is `GLINT_INSTALL_PROFILE_NOT_FOUND` (exit 7) | `themeActivation` |
| `glint profile export ID` | Writes the profile to a [profile package](../architecture/profile-format.md#profile-packages) (default `./<id>.profile.glint`; PRF-006). Values that are only valid on this computer, or that Glint does not know, are left out and listed in `removed`. Its themes are named, not copied. `--embed-themes` copies them, after a yes on the terminal or `--yes`, which JSON output needs (`GLINT_CLI_CONFIRMATION_REQUIRED`, exit 2, lists them with their licenses). A theme whose license does not let anyone pass it on is refused as `GLINT_INSTALL_EMBED_REFUSED` (exit 2) and nothing is written | `profileExport` |

A newer version of a theme never changes a profile by being installed: the
profile stays locked to the version it names until `theme update`, `set-surface`
or `theme use` names another one, also when the theme's source no longer has it.

Every shape also has `route` (`daemon` or `offline`).
`themePackage` (in `themeImport`, `themeList` and `themeActivation`) has
`id`, `version`, `digest`, `origin` (ADR 0006: `local`, ...), `source.kind`
and `source.locator` (the bundled theme's locator is
`bundled:official.default`), `size`, `installedAt` (Unix seconds),
`bundled` and `active`. `active` and `previous` are `{profile, digest,
revision}` or `null`.

Installer failures report the installer code in `details.installCode` and
the most specific code in `error.code` (`GLINT_IDENTITY_*` for identity
conflicts, `GLINT_PACKAGE_*` for export failures, `GLINT_STORAGE_*` for the
database). An ambiguous ID or unusable `-o` path is exit 2. The other installer
failures have the exit code of their class in the
[error taxonomy](#installer-failures-ins-006), or 1 when it has none (another
installer is at work, a disk error). Package verdicts from `import` use the
same codes as `theme validate`.

### `glint doctor` and `glint status` (CLI-003)

Read-only diagnostics. They never change state: the core is asked over IPC
with reads (`get-snapshot`, `get-status`), the state database is opened read-only and
only when it exists (`PRAGMA quick_check`, `user_version`, row counts), and
the installer is never opened, so no recovery runs and the installer lock is
never taken. Both exit 0 whatever they find (a broken installation is what
they report); exit 2 for usage, 1 when the support bundle cannot be written
(5 when access is refused, 15 when the disk is full).

`glint status` (`data` shape `status`): the core (`core.state` is `running`,
`not-running` or `unreachable`, with pid, lifecycle, sequence, server and
API version, or the `GLINT_IPC_*` error; `core.connections` counts the IPC
connections the core refused or timed out since it started, without who or
what was involved), the active profile (`theme.active`,
from the database or the active-theme record), the theme the core presents
(`theme.presented`, with its fallback reason), the installed count and the
number of core warnings. `theme.presented.resolution` explains every surface
(PRF-003): `surface`, `source`, `override`, `host`, `capability`,
`permissions` and `fallback`, as documented under
[resolution diagnostics](../architecture/profile-format.md#resolution-diagnostics);
the text output prints one line per surface.

`glint doctor` (`data` shape `doctor`) adds `checks` (`paths`, `database`,
`recovery`, `core`, `capabilities`, `theme` and, on Windows, `renderer`, each `ok`/`warn`/`fail`) and
`overall`; `system` (OS, family, architecture, session type reduced to a
fixed vocabulary, desktop/compositor hint, Wayland detection); `versions` (Glint, CLI
output schema, IPC API range, the core's server name, database, manifest
and entrypoint schema versions); `paths` (config, data and cache roots:
exists, real directory); `storage` (database present/readable, schema
version against the latest, quick check, active record, packages, profiles
and pins, i.e. install locks across all profiles); `installer` recovery state
(journalled installs and removals, interrupted applies, staging and trash entries);
`core`; `capabilities` (adapter, generation, advertised, usable, discovery
error, and `providers`: every provider the adapter advertises by its
registered name with its state; from the core); `renderer` (`backend`; on Windows
also the `webview` engine, its `version`, the `minimum` for themes from somebody
else and the `state` of the two, see [webview runtimes](../security/webview-runtimes.md)); `protocols` (IPC transport and API range; on Linux
the version of each Wayland protocol a desktop shell needs, see below);
`theme`; the core's `warnings`; and `privacy`.

The `database` diagnostic also reports the installed-release lock count for
the active database profile. It distinguishes a zero count, no active
profile, and unavailable state, and does not disclose lock identities.
The v1 `storage.pins` field remains the aggregate across profiles.

**Wayland protocols.** When `WAYLAND_DISPLAY` is set on Linux, `doctor`
connects to that compositor as any client does, reads the list of globals it
advertises and hangs up; it binds nothing and has a deadline of two seconds.
`protocols.wayland` is then `observed`, and `protocols.waylandProtocols` names
a fixed set (layer shell, workspaces, window lists, fractional scaling, idle,
session lock) with the advertised version, or `null` for one that is not
offered. It is `failed` with a stable code in `waylandError` when the
compositor could not be asked. This says what the compositor offers, not that
Glint can use it.

**Redaction by default.** Two layers:

1. Never collected, so never printed: Wi-Fi SSIDs, window titles, access
   tokens, environment variables (only `SESSIONNAME`, `XDG_SESSION_TYPE` and
   `XDG_CURRENT_DESKTOP` are read, and reduced to a fixed vocabulary;
   `WAYLAND_DISPLAY` and `XDG_RUNTIME_DIR` only name the socket to connect to
   and are never printed) and package contents. `privacy.notCollected`
   lists the uncollected categories. On Linux, `system.compositor` reports a
   recognized desktop hint (`gnome`, `hyprland`, `kde`, `niri` or `sway`) or
   `null` for missing, unknown or conflicting hints. It does not identify a
   running compositor. Unrecognized hint text is
   omitted even with `--include-sensitive`.
2. Replaced in free-form JSON values, the human text and the support
   bundle, longest match first and case-insensitively, with either slash:
   the Glint roots (`<glint-config>`, `<glint-data>`, `<glint-cache>`,
   `GLINT_HOME` as `<glint-home>`), the home directory (`<home>`, from
   `USERPROFILE`/`HOME`), the user name (`<user>`, from
   `USERNAME`/`USER`/`LOGNAME`) and the computer name (`<host>`, from
   `COMPUTERNAME`/`HOSTNAME`). A value shorter than three characters is not
   replaced (it would mangle unrelated text) and is named in
   `privacy.notRedacted`. JSON field names, fixed states, error codes and
   digests remain machine-readable. Unrecognized IPC states and malformed digests
   are omitted or masked; an unrecognized warning/error code in a redacted
   report is shown as `GLINT_REDACTED`.

`--include-sensitive` skips layer 2 for command output (and `status` then reports `dataDir`).
It needs confirmation: `--yes`, or answering `y` to a prompt on stderr when
stdin and stdout are terminals and `--json` is absent. Without either it is
a usage error, `GLINT_CLI_CONFIRMATION_REQUIRED` (exit 2); `--yes` without
`--include-sensitive` is `GLINT_CLI_USAGE`. Declining the prompt prints the
redacted report. Layer 1 always applies.

**Support bundle.** `glint doctor -o PATH` also writes
`{"kind": "glint-support-bundle", "bundleVersion": 1, "glintVersion", "report"}`
to `PATH`. Its `report` is always redacted, even when sensitive output was
confirmed for stdout. `data.bundle.path` names the file locally; the
exported `report.bundle` is null so its destination is not shared.

### Making a theme

```text
glint theme create my-theme
cd my-theme
npm install
glint theme build
glint theme validate
glint theme pack                 # my-theme.glint
glint theme import my-theme.glint
```

None of these commands asks a core, uses the network or changes the installed
themes, `import` excepted. Only `npm install` downloads something, from the
public registry and without an account.

**`glint theme create NAME [--template TEMPLATE]`** writes a new folder `NAME`.
`NAME` is lower-case letters, digits and single hyphens. A folder that exists is
never touched (`GLINT_CLI_EXISTS`).

| Template | What it is |
|---|---|
| `react-basic` (default) | A panel with a clock and workspaces, and a launcher |
| `react-full-shell` | The default theme under another name: panel, launcher, control center and clock |
| `widget` | One clock that floats on the desktop |
| `declarative` | A panel and a launcher in HTML and CSS. No scripts, no build |

The React templates carry `@glint/sdk` and the build tool in `vendor/`, because
they are not on npm yet.

**`glint theme build [PATH]`** runs the theme's build tool with Node.js 24 or
newer and Vite. `src/<folder>/index.html` becomes `dist/<folder>/index.html` with
scripts and styles whose names carry a digest of their content;
`dist/entrypoints.json` lists what each surface loads, and `dist/THIRD-PARTY.txt`
the licenses of what was bundled. The entries in `glint.json` are changed to the
built pages. `import "virtual:glint/tokens.css"` gives the
[design tokens](../architecture/design-tokens.md) as custom properties. An import
from the network is refused. What the
[browser baseline](../spec/browser-baseline.md) lacks is a warning with file and
line.

| Code | Meaning |
|---|---|
| `GLINT_CLI_NO_THEME` | No `glint.json` there |
| `GLINT_CLI_NO_NODE` | No `node` on this computer |
| `GLINT_CLI_BUILD_TOOL_MISSING` | `npm install` has not run |
| `GLINT_CLI_BUILD_FAILED` | The sources do not build; `details.buildCode` is `GLINT_BUILD_*`, or the code of a manifest or surface problem with its place in `details.pointer` |

**`glint theme dev [PATH]`** and **`glint theme preview [PATH]`** show a theme on a
simulated desktop in the browser (CRT-005, CRT-006). They print an address on this
computer and what is made up; Enter ends them. The theme passes the checks of an
import first. Clock, volume, battery, network and workspaces come from a script,
every permission counts as given, and changes such as the volume are refused unless
*Pretend that changes work* is ticked. Nothing is installed, no core is asked and
nothing on this computer changes.

- `--platform windows|linux:hyprland|macos` pretends to be a system with what Glint
  plans to offer there. A surface that needs something else is disabled with the
  reason, and the theme's other missing capabilities are warnings. **This does not
  certify that the theme works on a real system**, which the output says too.
- `--monitors 2560x1440@1.5,1920x1080` places up to four monitors with their scale
  side by side.
- `--compare PATH` (`preview` only) shows a second theme or version beside the first.
- *Less motion*, *More contrast* and *Text size* on the page show what somebody sees
  who asked their system for that; it [wins over the theme](../architecture/design-tokens.md#the-users-accessibility-settings).
  The first two start as your browser reports them.

`dev` takes a folder, builds it if it has sources, and does so again when a file
changes. Only the surfaces whose files changed are loaded again. When the new state
does not build or validate, the last good one stays, with the code and the place in
`glint.json`. The page beside the desktop is the inspector: surfaces, what is
missing on the platform, what was refused, and which renderer crashed.

A page that crashes or hangs is loaded again after a pause; at the fifth time the
default theme takes its place. A page that hangs may keep a process of the browser
busy until the browser is closed. What a browser other than Glint's own cannot switch
off is in the [renderer policy](../security/renderer-policy.md#gaps-for-rnd-008).

| Code | Meaning |
|---|---|
| `GLINT_PREVIEW_FIXTURE` | No such platform or monitor (exit 2) |
| `GLINT_PREVIEW_RELEASE`, `GLINT_PREVIEW_CONTENT` | The theme's files cannot be shown |
| `GLINT_PREVIEW_DEFAULT_THEME`, `GLINT_PREVIEW_IO` | The preview itself cannot be opened |

**`glint theme pack [PATH] [-o NAME.glint]`** validates the theme and writes the
package that was checked. Sources, `vendor/`, `node_modules/` and tool
configuration stay out of it. The same files always give the same package.

### `glint theme validate [PATH] [--strict]`

Validates a theme directory or a `.glint` archive (default: the current
directory) through the same pipeline the installer uses: `glint-sources`
`LocalSource` packs a directory deterministically and hands the archive to
the strict `glint-package` reader, which checks the archive structure, its
limits, the `glint.json` manifest (`glint-schema`), capability IDs, surface
definitions (`glint-surfaces`), referenced files and surface entrypoints,
executable content, remote references, active SVG content, the design tokens file
([design tokens](../architecture/design-tokens.md)) and the package's own list of
its files, if it has one ([package integrity](../architecture/package-integrity.md)).
The private staging copy is
removed afterwards; nothing is installed and no package script runs.

What passes is then read for problems that an installation does not care about.
In a project with sources, `src/` is read too, because a built page has no
elements to look at. A project without `dist/` is `GLINT_CLI_NOT_BUILT`.

| Code | Level | Meaning |
|---|---|---|
| `GLINT_LINT_FORBIDDEN_API` | error | A script uses something a theme does not have: the network, workers, `eval`, browser storage, `require` |
| `GLINT_LINT_INLINE_SCRIPT`, `GLINT_LINT_INLINE_STYLE`, `GLINT_LINT_FORBIDDEN_ELEMENT` | error | The [content security policy](../security/renderer-policy.md) stops this |
| `GLINT_LINT_MISSING_FILE` | error | A page, script or style names a file that is not in the theme |
| `GLINT_LINT_NOT_BUILT`, `GLINT_LINT_STALE_BUILD` | error | A script imports a package by name, or `dist/entrypoints.json` does not fit the theme |
| `GLINT_COMPAT_*` | warning | This Glint, its SDK or its renderer is not one the theme asks for ([manifest compatibility](../architecture/manifest-compatibility.md)) |
| `GLINT_A11Y_LABEL` | warning | A button, link, field, picture or page without a name for a screen reader |
| `GLINT_A11Y_LANGUAGE` | warning | A page without `lang` |
| `GLINT_A11Y_KEYBOARD` | warning | An element that reacts to a click but not to the keyboard, or a positive `tabindex` |
| `GLINT_A11Y_FOCUS` | warning | A focus ring that is taken away and not replaced |
| `GLINT_A11Y_MOTION` | warning | Something moves and never asks for reduced motion |
| `GLINT_A11Y_CONTRAST` | warning | Text below 4.5 to 1 on the background of the same CSS rule, with token values of the default color scheme |

An error makes the command fail with `invalid-package` (exit 4), the code of the
first one, and all of them in `error.details.findings`. `--strict` does the same
for warnings; it is the bar for the official library. Every finding has `level`,
`code`, `file`, `line` and `message`.

The lint reads files and runs nothing. It cannot see what a script draws or how a
page behaves, so a theme that passes still needs a try with a keyboard and a
screen reader. `data.notChecked` says so, together with who published the package
(there is no signing scheme yet, SEC-005).

`data` on success:

| Field | Meaning |
|---|---|
| `valid` | Always `true` on success |
| `source.kind`, `source.path` | `local-directory` or `local-archive`, canonical path |
| `package.*` | `id`, `name`, `version`, `license`, `glint` requirement, `platforms`, `surfaces`, `requiredCapabilities`, `optionalCapabilities` |
| `archive.*` | `sha256` (of the validated archive; for a directory, of the deterministic pack), `size`, `files`, `totalUncompressed` |
| `integrity` | `verified` when every file matches the package's own `package-integrity.json`, `absent` when it has none. A package that does not match is refused as `hash-mismatch` |
| `signing` | Always `unsigned`; a list of digests is not a signature |
| `warnings` | Findings that did not make the theme fail |
| `checked`, `notChecked` | Check names that ran and that nothing can check here |

Failures keep the most specific library code in `error.code`
(`GLINT_MANIFEST_*`, `GLINT_SURFACE_*` or `GLINT_TOKENS_*` over
`GLINT_PACKAGE_*` over `GLINT_SOURCE_*`) and the whole chain in
`error.details` (`sourceCode`, `packageCode`, `manifestCode`, `surfaceCode` or
`tokenCode`, `pointer`).

For a refused tokens file `error.details.tokenProblems` lists every problem as
`code`, `pointer` and `message`: all missing tokens and all colour pairs below
their contrast minimum, not only the first. `glint theme import` reports the
same error for the same package, offline and through a running core.

## Exit codes

| Code | Kind | Meaning |
|---|---|---|
| 0 | `ok` | The command did what it reports |
| 1 | `failure` | Anything else: I/O error, internal error |
| 2 | `usage` | Unknown command or option, missing or extra argument, interactive mode without a terminal |
| 3 | `unsupported` | Recognised but not implemented or not supported here, or a theme file whose path would be too long in Glint's data directory |
| 4 | `invalid-package` | A theme package failed validation |
| 5 | `permission-denied` | The operating system refused access, or Glint's staging directory is not one only Glint made |
| 6 | `daemon-unavailable` | A Glint core runs (or is shutting down) but cannot be asked: not serving IPC yet, busy, incompatible; or none runs and `--require-core` was given. Nothing was changed |
| 7 | `not-found` | A named file, directory, theme, profile or registry does not exist |
| 8 | `timeout` | The core did not answer in time (`GLINT_IPC_TIMEOUT`) |
| 9 | `auth-required` | The source of a theme or the registry needs a sign-in |
| 10 | `download-failed` | The theme or a registry's index could not be downloaded, for example offline |
| 11 | `hash-mismatch` | Stored files no longer match their digest, a download does not have the expected one, or a package does not match its own `package-integrity.json` |
| 12 | `invalid-manifest` | `glint.json` is missing or invalid |
| 13 | `missing-capability` | The theme requires something this system does not offer now |
| 14 | `dependency-conflict` | The change conflicts with an installed release or a profile that uses it |
| 15 | `filesystem-full` | The disk is full |
| 16 | `renderer-start-failed` | The theme's surfaces could not be opened; the previous theme is kept |
| 17 | `native-apply-failed` | A native setting could not be changed; everything was put back |
| 18 | `rollback-incomplete` | Native settings may still carry a value that was to be undone, or an interrupted change waits for `glint recover` |

`glint --help` prints this table and `glint --help --json` returns it as
`data.exitCodes`.

### Installer failures (INS-006)

Codes 9 to 18, together with `unsupported` (3), `invalid-package` (4),
`permission-denied` (5) and `not-found` (7), are the classes of the installer
[error taxonomy](../plan/05-distribution/installer-lifecycle-and-updates.md#error-taxonomy):
`unsupported-platform`, `invalid-archive`, `permission-denied` and
`source-not-found` in its words. Such an error has two more fields:

- `details.taxonomy`: the class's name in the taxonomy.
- `details.hint`: what to do about it, for a person. Without `--json` it is the
  second line of the error (`  hint: ...`).

`error.code` stays the exact cause. The table is `InstallerFailure` in
`crates/glint-installer`; the manager shows the same messages and hints.

## JSON output

With `--json`, stdout holds one document matching
[`schemas/glint-cli-output-v1.schema.json`](../../schemas/glint-cli-output-v1.schema.json)
for success and failure alike:

```json
{
  "schemaVersion": 1,
  "glintVersion": "0.0.0",
  "command": "theme update",
  "ok": false,
  "exitCode": 3,
  "error": {
    "kind": "unsupported",
    "code": "GLINT_CLI_NOT_IMPLEMENTED",
    "message": "`glint theme update` without `--check` is not implemented yet (planned in INS-008); nothing was changed",
    "details": { "plannedIn": "INS-008" }
  }
}
```

| Field | Meaning |
|---|---|
| `schemaVersion` | Envelope version, `1`. Fields are only added within a version |
| `glintVersion` | Version of the binary |
| `command` | Recognised command words, or `null` when the first word was not recognised |
| `ok` | `true` exactly when `exitCode` is `0` |
| `exitCode` | The process exit code |
| `data` | Success only: the command's payload (object) |
| `error` | Failure only: `kind` (the exit code's kind), `code` (stable `GLINT_*` code), `message` (human text, not a contract) and `details` (object) |

Keys may appear in any order. Match on `exitCode`, `error.kind` and
`error.code`, never on `message`.

CLI-level codes: `GLINT_CLI_USAGE`, `GLINT_CLI_UNKNOWN_COMMAND`,
`GLINT_CLI_MISSING_SUBCOMMAND`, `GLINT_CLI_NOT_IMPLEMENTED`, `GLINT_CLI_IO`,
`GLINT_CLI_DAEMON_UNAVAILABLE`, `GLINT_CLI_CONFIRMATION_REQUIRED`,
`GLINT_CLI_NO_UPDATE_SOURCE`. Errors from the core keep their
`GLINT_IPC_*` code (`details.ipcCode`, `details.ipcCategory`).

The schema also defines the documented per-command `data` shapes under
`$defs/data` (`registryList`, `registryAdd`, `registrySync`, `themeBrowse`,
`themePreview`, `themeImport`, `themeList`, `themeExport`, `themeRemove`,
`themeActivation`, `themeInfo`, `permissionGrants`, `permissionRevoke`,
`applyRecovery`, `status`, `doctor`, with the shared `coreState` and
`presentedTheme`); the envelope's `data` stays a plain object, and tests
validate each command's `data` against its shape.

## Tests

- `cargo test -p glint-cli --test cli_registry` runs the registry and download
  commands offline on every system and, on Linux, against a server on the same
  computer that stands in for GitHub over real TLS.
- `cargo test -p glint-cli --test exit_codes` checks usage, unsupported,
  invalid-package and not-found exits through the binary, including
  non-Unicode usage errors in JSON mode on Unix. It validates each JSON
  document against the schema and checks every documented failure
  kind/exit code pair, and that dangerous sources are refused as path
  arguments.
- Unit tests in `apps/cli/src` cover the parser, the interactive-mode rule
  and the mapping of typed source and installer errors (including
  `permission-denied`) to exit codes.
- `cargo test -p glint-cli --test cli_roundtrip` runs import, list, export,
  re-import, remove, `theme use` and `safe-mode` with a temporary
  `GLINT_HOME` (including an invalid archive that must leave the active
  theme unchanged, a damaged store entry, a corrupt database and one this
  build cannot use, and an archive from another ZIP tool) and validates every
  `--json` document and its `data` shape.
- `cargo test -p glint-cli --test recovery` interrupts a theme change in the
  real installer and runs `glint recover`, offline and through a running core.
- `cargo test -p glint-cli --test ipc_client` starts a real `glint-daemon`
  with a temporary `GLINT_HOME` (building it once if the workspace has not)
  and checks that import, use, list, export, remove and safe mode go
  through it (`route: daemon`, no `GLINT_INSTALL_BUSY`), that the change is
  visible to a second IPC client (a subscription delta and a fresh read),
  that the same state is read offline once the core stopped, that a core
  holding the instance lock without IPC is exit 6 and changes nothing, that
  a stale endpoint record is ignored and that a slow operation is exit 8.
- `cargo test -p glint-cli --test permissions` runs `theme info`,
  `theme revert`, `permissions list` and `permissions revoke`, offline and
  through a running core, with consent recorded by the permission engine.
- `cargo test -p glint-cli --test theme_chooser` types into the chooser on a
  pseudo-terminal (Unix) and checks everywhere that a pipe is never read.
- `cargo test -p glint-cli --test doctor` runs `doctor` and `status`
  offline and against a real `glint-daemon`, with a `GLINT_HOME`, home
  directory, user name, computer name and token-like environment values
  made up for the test, and checks that default JSON, text and the support
  bundle contain none of them, that `--include-sensitive` needs `--yes`,
  and that every document matches its `data` shape.
