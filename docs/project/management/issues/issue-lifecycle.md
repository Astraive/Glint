# Issue lifecycle

| State | Evidence before setting it |
| --- | --- |
| Backlog | Record a scoped outcome, sources and known gaps. Filing or publication is not implementation evidence. |
| Ready | Named responsibility and acceptance criteria are clear; fixtures and needed environments are available; direct hard blockers are satisfied and an atomic task fits S/M/L. |
| In Progress | An owner has accepted the work and can link the active branch or PR when it exists. |
| In Review | Review the exact diff and proof against the ticket. Keep verification here rather than inventing a board column or a passing result. |
| Blocked | Record the exact prerequisite, missing hardware/input, or decision, its owner, and what would permit work to resume. Do not equate all blocked states with a dependency issue. |
| Done | Reviewed evidence satisfies the criteria, accepted code is on `main` where applicable, and the issue is closed with proof. Audit the project item rather than treating its value as proof. |

For a partial PR, link the issue without a closing keyword. If a genuine closure no longer holds, reopen with the failed criterion or regression evidence, set the truthful workflow state, and recheck affected dependents. A duplicate or abandoned issue may be closed without completion; record the reason and link its replacement where one exists. See [delivery workflow](../delivery/pull-request-workflow.md) and [gate evidence](../delivery/acceptance-gates.md).
