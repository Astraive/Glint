# Fuzzing untrusted input

SEC-007. [`cargo-fuzz`](https://rust-fuzz.github.io/book/cargo-fuzz.html) targets in [`fuzz/`](../../fuzz/Cargo.toml) feed generated input to every parser that reads a file Glint did not write:

| Target | Code under test | Seeds |
|---|---|---|
| `manifest` | `glint_schema::parse_theme_manifest` | the SCH-002 corpus in `tests/package-fixtures/manifests/` |
| `profile` | `glint_schema::parse_profile` | `tests/profile-fixtures/*/profile.json` |
| `profile_lock` | `glint_schema::parse_profile_lock` | `tests/profile-fixtures/*/profile.lock` |
| `archive` | `glint_package::inspect_archive_in`, on real files | the [hostile archives](package-fixtures.md) (PKG-002) that `security.rs` and `references.rs` generate, up to 64 KiB each |

## What is checked

[`tests/harness/fuzz_checks.rs`](../../tests/harness/fuzz_checks.rs) holds the invariants. For every input:

- nothing panics;
- whatever is refused gets a typed `GLINT_MANIFEST_*`, `GLINT_PROFILE_*` or `GLINT_PACKAGE_*` error;
- an accepted package stays within `PackageLimits` (reduced for fuzzing), both as reported and on disk;
- the archive reader writes only below the staging root and leaves it empty.

libFuzzer adds the bounds on time and memory: 10 seconds per input, 64 MiB for one allocation and 1 GiB in total. The targets run with AddressSanitizer and debug assertions.

## When it runs

The [Fuzzing workflow](../../.github/workflows/fuzz.yml) gives each target 60 seconds on a pull request that touches the parsers, the reader or the fuzz code, and 25 minutes every Sunday. Each run first proves itself: it plants a panic, lets the fuzzer find it and minimise the input, and checks that the replay suite fails on that input while the panic exists and passes once it is gone.

`cargo test --workspace` replays [`tests/fuzz-regressions/`](../../tests/fuzz-regressions/main.rs) and the committed seeds on Linux, Windows and macOS. That needs neither nightly Rust nor a fuzzer.

A quiet run is a release-gate input, not proof that the parsers are free of defects.

## Running it locally

On Linux with rustup and a C++ compiler:

```sh
cargo install cargo-fuzz --version 0.13.2 --locked
scripts/fuzz.sh 60                # every target, 60 seconds each
scripts/fuzz.sh --planted-panic   # the self-check
```

## When it finds something

A crash can be an undisclosed vulnerability, and CI logs are public. So CI prints the target, the seed and the place of the failure, but never the input. The self-check prints only an input that it has just seen trigger the planted panic.

1. Do not open a public issue or pull request. Repeat the run locally with the printed command; the input lands in `fuzz/artifacts/<target>/`. If it does not come back, give the run more time.
2. Report it through the private route in [SECURITY.md](../../SECURITY.md) and triage it there.
3. Minimise it from `fuzz/`: `cargo +nightly fuzz tmin <target> artifacts/<target>/<file>`.
4. Fix the defect and, in the same pull request, commit the minimised input as `tests/fuzz-regressions/<target>/<short-description>`. Give it a `.json` extension only if it is valid JSON, because the repository check parses those files.

`tests/fuzz-regressions/manifest/planted-panic.json` came out of the self-check, not out of a real defect.
