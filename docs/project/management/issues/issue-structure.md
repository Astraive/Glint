# Issue structure

Use the appropriate [issue form](https://github.com/Astraive/Glint/issues/new/choose) for a new report. Before assigning an ID, search the [existing issues](https://github.com/Astraive/Glint/issues?q=is%3Aissue) and check the responsible epic. A casual report can be triaged without a stable ticket ID; a canonical ticket must have one and follow [issue conventions](../../../issue-conventions.md). Do not infer a ticket ID from a GitHub issue number.

## Canonical issue checklist

| Record | What the reviewer needs |
| --- | --- |
| Title and metadata | Stable ID, one outcome, owning epic, milestone, type, kind, area, priority, size, and applicable platforms. |
| Summary, context and scope | Observed problem or deliverable, why it matters, what is explicitly excluded, affected code paths or contracts, needed assets and prerequisites. |
| Requirements and acceptance | Numbered requirements with checkable results; include failures, negative cases, or unsupported environments relevant to that change. |
| Test plan | Action or exact command, expected result, relevant desktop environment, and the result to capture. Say proposed or not run until evidence exists. |
| References and tracking | Pin the source revision and cite the exact heading. Record explicit direct blockers and separately list related issues, evidence location and project metadata. |

[WIN-012](https://github.com/Astraive/Glint/issues/253) is a good example of a compatibility research ticket: the observable outcome is a row in a named Windows 10 test matrix with differences and support limits, not an assumption that Windows 11 evidence transfers. For canonical publication, [validate the external record](../../../backlog-validation.md) and follow the [publication runbook](../../../backlog-publication.md).
