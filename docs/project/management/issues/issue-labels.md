# Issue labels

Apply the [static label registry](../../../../.github/project-management/labels.json), which records exact spelling, descriptions, and colors. Canonical families determine classification; optional GitHub defaults and bot labels do not substitute for them.

| Family | Assignment rule | Glint example |
| --- | --- | --- |
| Priority | Exactly one P0–P3 with a product, gate, or dependency rationale. | `priority:P2` on a standard platform research task |
| Size | Exactly one S/M/L; XL for roadmap/epic coordination only. | `size:M` for a bounded test-matrix investigation |
| Work type / kind | Exactly one `type:*` and one `kind:*`; do not use an epic as a replacement for decomposition. | `type:research` plus `kind:task` |
| Area | Exactly one area owns the outcome; the prefix map is in [issue conventions](../../../issue-conventions.md#stable-ticket-identifiers-and-hierarchy). | `area:windows-host` |
| Platform | One or more exact targets; use `platform:all` only for genuinely shared behavior and do not interpret it as native support. | `platform:windows` |
| Critical path | A derived dependency-graph result, not a synonym for P0. | `path:critical`, when actually computed and verified |

Use `breaking` for a change that needs migration notes and `dependencies` or `github_actions` for their documented repository automation uses. Keep canonical colors and meanings; do not recreate a second label family for the same purpose. Git tags are release identifiers, not issue labels; see [milestones and releases](../planning/milestones.md).
