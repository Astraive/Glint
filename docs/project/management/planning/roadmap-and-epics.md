# Roadmap and epics

[ROADMAP-001](https://github.com/Astraive/Glint/issues/4) coordinates the application milestones. Its original descriptions are planning records, not a current inventory of runnable code or native support. Start from the exact requirement in the [frozen roadmap](../../../plan/06-engineering/roadmap-milestones-and-success.md), then check the current [module boundaries](../../../architecture/module-boundaries.md) and applicable [decision record](../../../adr/README.md).

1. Give each outcome one owner: for example package formats and provenance, the core and permissions, programmable surfaces and SDK, manager UI, native host adapters, or release and quality.
2. Split the epic into reviewable tasks, each with one observable result, owner, milestone, direct dependencies and an exact source heading. Put separately testable pieces in separate tickets.
3. Assign a gate only to accepting a milestone, not to authoring all its implementation. Keep unsupported or untested platform tuples visible as limitations and not-run evidence.
4. If the frozen plan and current implementation differ, record the decision explicitly and update the living spec or ADR. Don't silently rewrite the archive or use a GitHub issue edit to imply a new contract.

Keep the ticket prefix and parent stable. Prefer checking the [current issue catalog](https://github.com/Astraive/Glint/issues?q=is%3Aissue) over copying a roadmap's historical child list into a second tracker.
