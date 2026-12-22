# Project views

Start from the [tracked view configuration](../../../../.github/project-management/project.json), which defines intended labels/filters, layout, visible fields, grouping and sort order. To see only application work on the live board, filter by native repository `Astraive/Glint`; don't save over a shared view during routine triage.

| Use | View in the registered model |
| --- | --- |
| Phase and workflow | Master Roadmap board: Phase columns, Status swimlanes; Priority then Milestone. |
| Triage and active work | All Backlog Items, Ready for Development, Currently Blocked, and Completed Work. |
| Sequencing and scope | Milestone Roadmap, Epics, and P0 Critical Path. The milestone view is a table without fabricated dates. |
| Platform ownership | Windows Development, Linux Development, and macOS Development. Platform filters route work; they do not establish support. |
| Capability and readiness | Core & Packages, Surfaces & SDK, Distribution & Registry, QA and Verification, Security, and Release Readiness. |

An issue missing from a view may be filtered out, not a missing issue or Project item. Audit ownership, repository links, field visibility, filters, grouping axes, ordered sorts and Slice by separately. Follow the [view verification procedure](../../../github-setup.md#verification-and-limitations) and use the UI where the API cannot verify a setting. This table describes intended views, not their live presence.
