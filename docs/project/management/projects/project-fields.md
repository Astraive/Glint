# Project fields

Use the [versioned field definition](../../../../.github/project-management/project.json) as the intended schema and confirm field IDs and values on the real board before acting. Prefer native fields over custom shadows.

| Field group | Source and use |
| --- | --- |
| Title, Repository, Milestone, Labels, Assignees, parent/sub-issue progress, Updated | Native GitHub data. Never invent an assignee, a timestamp, a milestone, or a parent. |
| Status | Board workflow, using Backlog, Ready, In Progress, In Review, Blocked and Done. Preserve existing item progress; don't infer Done from an item or a single merge. |
| Priority, Size, Work type, Kind, Area, Platform | Mirror the canonical issue metadata. Work type is distinct from native Type and from Kind. Preserve all platform values; use the labels as fallback when live multi-select support is unavailable. |
| Phase, Target release | From the milestone definition, not from a date or a release claim. |
| Blocked | Derived from unresolved hard dependencies. Status: Blocked can additionally describe a workflow hold. |
| Effort | Planning estimate in person-days. Leave unset when unestimated; do not add container effort to child totals. |

Don't migrate or rename existing field options simply to match documentation. Compare intended and observed values, keep the real issue data authoritative, and record unsupported or unauthorized operations. See [issue conventions](../../../issue-conventions.md#milestones-and-project-fields).
