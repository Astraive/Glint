# Glint project management

Use this handbook to move Glint work from a source requirement to a verified outcome. It covers the application repository: the core runtime, package lifecycle, creator and manager tools, platform adapters, and their delivery gates. The [master roadmap issue](https://github.com/Astraive/Glint/issues/4) tracks the program; the [frozen plan](../../plan/README.md) explains design intent; [module boundaries](../../architecture/module-boundaries.md) and the [changelog](../../../CHANGELOG.md) describe what has actually landed.

| Need | Start here |
| --- | --- |
| File, classify, and run a ticket | [Issue structure](issues/issue-structure.md), [types](issues/issue-types.md), [labels](issues/issue-labels.md), [lifecycle](issues/issue-lifecycle.md), [dependencies](issues/issue-dependencies.md) |
| Find work or audit Projects v2 | [Project structure](projects/project-structure.md), [fields](projects/project-fields.md), [views](projects/project-views.md), [automation](projects/project-automation.md) |
| Sequence work | [Roadmap and epics](planning/roadmap-and-epics.md), [milestones](planning/milestones.md), [prioritization](planning/prioritization.md) |
| Review and close an outcome | [Acceptance gates](delivery/acceptance-gates.md), [pull request workflow](delivery/pull-request-workflow.md) |

## Sources of truth

- **Authoring:** canonical backlog content and publication receipts are stored outside Git. [Backlog validation](../../backlog-validation.md) explains the boundary.
- **Published work:** use the live issue and its evidence for state, ownership, and scope. Use the Projects board as a view over issues, not as a replacement for them.
- **Configuration:** [issue conventions](../../issue-conventions.md) and the [versioned project definition](../../../.github/project-management/project.json) define intended structure. [GitHub setup](../../github-setup.md) describes audit and apply modes; live checks are separate.
- **Delivery:** task closure, gate sign-off, release publication, and native platform support are separate decisions. Consult the [environment matrix](../../quality/test-matrix.md) and [release process](../../release-process.md) before making a support or release claim.

This handbook does not replace the frozen plan, register new tickets, or configure GitHub.
