# Package integrity list (`package-integrity.json`)

Status: *proposed* v1 format (PKG-006), not a frozen standard. Parser:
[`glint-schema` `integrity.rs`](../../crates/glint-schema/src/integrity.rs).
Schema: [`glint-package-integrity-v1.schema.json`](../../schemas/glint-package-integrity-v1.schema.json).

A `.glint` package may carry a list of its own files at its root:

```json
{
  "schemaVersion": 1,
  "fileCount": 2,
  "files": {
    "glint.json": "sha256:<64 lowercase hexadecimal digits>",
    "theme/tokens.json": "sha256:<64 lowercase hexadecimal digits>"
  }
}
```

- `files` names every file of the package, by its path from the package root,
  except `package-integrity.json` itself. Directories are not listed.
- `fileCount` is the number of those files.
- All three fields are required. Unknown fields, duplicate keys and documents
  over 4 MiB are refused. `$schema` is an editor hint and is ignored.

The list is optional. When it is there, `glint-package` holds the package to it
on every read, so on `glint theme validate`, on import, and in the packer:

| Package | Result |
|---|---|
| No list | accepted, `integrity: absent` |
| Every file matches, and there is no other file | accepted, `integrity: verified` |
| A file has other content | `GLINT_PACKAGE_HASH_MISMATCH`, class `hash-mismatch` |
| The count or the set of files differs | `GLINT_PACKAGE_FILE_SET_MISMATCH`, class `hash-mismatch` |
| The list cannot be read | `GLINT_PACKAGE_INVALID_INTEGRITY`, class `invalid-archive` |

The packer never writes or updates the list. A theme directory with a stale one
is refused, so that a packed theme always passes the reader.

## What it does not say

The list is not a signature. It comes from the same place as the files, so
whoever changes a package can also write a new list. It finds damage and
files that were changed by mistake; it does not say who published the package.
Glint therefore reports every package as `unsigned`, with or without a list,
until there is a signing scheme (SEC-005).
