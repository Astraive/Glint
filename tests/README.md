# Tests

QA-001. Most tests belong next to the code they test, in the crate's `src/` or `tests/`. This directory is for what no single crate owns.

| Path | Holds | Convention |
|---|---|---|
| `harness/` | The `glint-tests` library: `Sandbox`, `FakeHost`, `FakeClock`, `Core` | Shared by the suites below. A helper that only one crate needs stays in that crate |
| `integration/` | Several crates together, in one process | Real core, daemon, installer and database on a `FakeHost`. One module per workflow, listed in `main.rs` |
| `e2e/` | The built `glint` and `glint-daemon` programs | Drive them as a user would and assert only on output, exit codes and what a later command sees. One module per workflow |
| `performance/` | `measure.mjs`: what the core and a theme cost on this computer | Prints numbers with the machine they belong to; see the [first ones](../docs/performance/baseline.md). It fails only for a theme that keeps a processor busy while nothing happens |
| `visual/` | Pictures of every surface of the default theme and the examples | Compared on Windows in a real WebView2 (`pnpm run test:visual`). CI prints a picture that is new or differs into its log; `show.mjs` writes it to a file. Look at it before you make it a baseline |
| `fuzz-regressions/` | Minimised fuzz findings and their replay | See [fuzzing](../docs/security/fuzzing.md) |
| `package-fixtures/`, `profile-fixtures/` | Committed input shared by crates and by the TypeScript packages | See their README files |
| `fixtures/` | Recorded input for CI gates | See its README files |

Run them with `cargo test --workspace --locked`, as CI does on Linux, Windows and macOS, or alone with `cargo test --locked -p glint-tests`.

## Isolation

- **Files.** Each test makes its own `Sandbox`: a temporary directory with `home/` (`GLINT_HOME`), `work/` (the current directory of commands) and `user/` (where every variable naming a user directory points). It is removed at the end. Finish with `assert_contained()`, which fails if anything was written outside `home/` and `work/`.
- **Time.** `FakeClock::at` stops the clock behind Glint's own timestamps on the current thread; `advance` moves it. Do not sleep to make time pass. The clock is a test-only feature of `glint-storage` that no shipped package enables. Cargo merges features across a build, so `cargo build --workspace` also turns it on in `glint` and `glint-daemon`: build programs for release by package, as in `cargo build --release -p glint-cli -p glint-daemon-app`. It does not cover deadlines, which use the monotonic clock, or other processes, so end-to-end tests run on real time.
- **Host.** `FakeHost` stands in for the desktop: it advertises exactly the capabilities a test names and records the surfaces Glint opens. For system readings such as battery and volume, use `glint_system::mock`.
- **Network.** Tests use none.

A fake shows how Glint reacts to a host, never how a real desktop behaves. Native claims need a recorded run on that desktop; see the [test matrix](../docs/quality/test-matrix.md).

## Definition of done

A ticket is done when each acceptance criterion has a test that fails without the change, or a recorded observation where a test cannot show it, and that evidence can be checked by someone else:

- **Tests:** named, committed and run by CI. Link the run.
- **Observations:** command or steps, exact environment and result, recorded as the [test matrix](../docs/quality/test-matrix.md#recording-environment-evidence-for-spikes) describes.

A pull request description that says something works is not evidence. Neither is a skipped test, or a green build for a claim about a desktop. Whatever has not been run is listed as not run.
