# Prioritization

| Priority | When to use it |
| --- | --- |
| P0 | A critical failure or real milestone blocker: state the affected acceptance criterion or hard dependency and why later work cannot proceed. |
| P1 | A required capability or meaningful risk reduction with a defined, reviewable outcome. |
| P2 | Standard planned work; e.g. [Windows 10 compatibility research](https://github.com/Astraive/Glint/issues/253) is not evidence of current Windows 10 support. |
| P3 | Optional or deferred improvement; preserve rationale without promising a date. |

Size is estimated implementation effort, not priority: S is up to one person-day, M is over one through three, L is over three through five. XL is containers only, up to eight coordination person-days; split atomic work that exceeds L. Dependencies determine readiness, and the estimated critical path is the longest weighted hard dependency chain, not the set of P0 issues or a delivery calendar. See the [label definitions](../../../../.github/project-management/labels.json) and [validation reports](../../../backlog-validation.md#derived-reports).

When selecting work, check hard blockers and fixtures first, then close complete, reviewable outcomes before starting more. If native evidence is blocked, record the missing environment and continue independent eligible work. If priorities change, update the reason and affected gate; don't silently move scope or lower a bar to close a ticket.
