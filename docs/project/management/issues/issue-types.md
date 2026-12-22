# Issue types

**Kind** describes a ticket's role in the hierarchy. **Work type** describes what the ticket delivers. They are independent; choose one of each for canonical work.

| Kind | Appropriate use | Glint example |
| --- | --- | --- |
| Roadmap | One program-level container; coordinates evidence and milestone order. | [ROADMAP-001](https://github.com/Astraive/Glint/issues/4), `type:epic` |
| Epic | One workstream with separately executable children. | [WIN-EPIC](https://github.com/Astraive/Glint/issues/63), `type:epic` |
| Task | An atomic result, maximum size L. Implementation, bug, research, maintenance, or documentation are choices under Work type. | [WIN-012](https://github.com/Astraive/Glint/issues/253), `type:research` |
| Gate | Evidence-based acceptance of one milestone; not a parent or substitute for shipping its child deliverables. | [QA-M4](https://github.com/Astraive/Glint/issues/263), `type:test` |

Use the bug form for an observed deviation, feature for proposed capability, research for a time-boxed question with a go/no-go outcome, QA for a test or gate, and task for a scoped piece of delivery. See the [issue form chooser](https://github.com/Astraive/Glint/issues/new/choose) and [canonical taxonomy](../../../issue-conventions.md#shared-label-taxonomy). For undisclosed vulnerabilities, use the [private reporting route](../../../../SECURITY.md), not a public issue.
