# Package fixtures

Synthetic test inputs for the Glint package and manifest parsers.

| Fixture | Ticket | Purpose |
|---|---|---|
| `valid-minimal/glint.json` | SCH-001 | Smallest theme manifest the proposed v1 parser accepts: exactly the fields `schemas/glint-theme-v1.schema.json` marks as required |
| `manifests/valid/`, `manifests/invalid/` | SCH-002 | Golden manifest corpus shared by the Rust parser (`cargo test -p glint-schema --test fixtures`) and the TypeScript validator (`corepack pnpm@10.18.0 --filter @glint/theme-schema test`) |
| `manifests/expectations.json` | SCH-002 | Expected warnings for every valid fixture and the expected error code and JSON Pointer for every invalid fixture, plus the full error and warning code lists |
| `surfaces/cases.json` | SRF-001, SRF-006 | Golden surface definition cases (`surfaces.<id>` entries) with expected resolved definitions or error code and JSON Pointer, run by `cargo test -p glint-surfaces --test surface_manifest` and `corepack pnpm@10.18.0 --filter @glint/theme-schema test`. Both must match the same expectations |
| `tokens/base.json`, `tokens/cases.json` | PKG-009 | Golden design token cases with the expected values or the complete list of error codes and JSON Pointers, run by `cargo test -p glint-schema --test tokens`, `cargo test -p glint-package --test tokens`, `cargo test -p glint-cli --test theme_validate_tokens` and `corepack pnpm@10.18.0 --filter @glint/theme-schema test`. A case edits the text of `base.json`, which is also the tokens file of the synthetic themes in the Rust tests |
| `registry/cases.json` | REG-001 | Registry indexes that are valid, invalid with the JSON Pointer of the mistake, or valid for the schema and refused by Glint. Run by `cargo test -p glint-schema --test registry`, and checked once with `jsonschema` 4.26.0 against `schemas/registry-v1.schema.json` of `glint-library` at `128d0a5` |
| `manifests/version-strings.json` | SCH-002 | SemVer versions and requirements both validators must accept or reject identically |

The surface corpus tests execute both validators. Keep decimal and exponent
spellings as written: ordinary JavaScript numbers lose the distinction
between an integer literal and an integral float used by the Rust parser.

Invalid fixtures that are not well-formed JSON use the `.txt` extension so
the repository JSON check does not treat them as broken files. Every file in
`manifests/valid/` and `manifests/invalid/` must have exactly one entry in
`expectations.json`; both test suites enforce this.

Provenance: every file here is written by hand for this repository and
contains no personal data, third-party trademarks, fonts or images. It is
covered by the repository [MIT license](../../LICENSE). The manifest format is
*proposed* and these fixtures change with it.
