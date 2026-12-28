# Measurement policy

Glint measures nothing about its users (REL-008). There is no telemetry, no
crash upload, no usage counter and no server that could receive one.

What the project wants to know about itself comes from three places only:

| Signal | Where it comes from |
|---|---|
| Installs that succeed | the [release dry run](../../.github/workflows/release-dry-run.yml) and people who try a build by hand |
| Time from an idea to a packed theme | creators who tell us. `cargo test -p glint-cli --test creator_roundtrip -- --ignored` only checks that the way works; it takes no time |
| Restores that succeed | `cargo test -p glint-installer --test rollback --test transaction`, and the wallpaper tests on each system |
| Which capabilities a system has | `glint doctor`, on the computer of the person who runs it |
| Memory and processor time when idle | benchmarks that a person runs and writes down with the machine they used |
| Export and import without a loss | `cargo test -p glint-package --test roundtrip` |

## Rules

- **Off is the only default.** A measurement on a user's computer needs a
  decision record, a setting that is off, and a yes from the user. There is no
  such setting today.
- **It stays there.** `glint doctor` prints a report, and `-o FILE` or the
  manager's Settings page saves it. Names, folders and network names are
  replaced in it. Nothing sends it; the user can attach it to an issue.
- **No central service.** Glint asks a server only for themes: the registries
  and Git repositories in `config.toml`, when it needs their lists or a theme.
  Such a server sees a request like any web server does. `[network] offline =
  true` ends that too. Glint sends no identifier and no list of what is
  installed.

## How this is checked

- `python scripts/security-audit.py`: no crate but `glint-sources` can open a
  connection.
- `cargo test -p glint-schema --test config_merge`: the defaults hold no
  measurement setting, and their only address is that of the official library.
- `pnpm --filter @glint/desktop test`: the Settings page says that there is no
  telemetry, and saves no report before the user asks.
