# Pull request workflow

Follow [Contributing](../../../../CONTRIBUTING.md), the [PR template](../../../../.github/pull_request_template.md) and [repository conventions](../../../issue-conventions.md#pr-title-and-commit-conventions). Keep changes scoped, use the real ticket ID in the PR title, and describe the platforms and boundaries touched. Use a docs or spike template when that better describes the proof.

1. **Open:** link the ticket and acceptance criteria. Use a non-closing reference for partial work or when a manual test is still required. Record exact commands and outcomes, and mark unrun checks honestly.
2. **Review:** review the exact head and acceptance criteria independently when possible. Verify compatibility for changes to schemas, manifests, IPC, CLI, or SDK contracts, and link the migration note when needed. Required GitHub checks and review conversations must be satisfied; a green compile doesn't verify desktop behavior.
3. **Merge:** use a normal merge commit into `main` with the reviewed changes, as recorded in [ADR 0012](../../../adr/0012-normal-merge-commits.md). No squash/rebase or administrative bypass.
4. **Close:** verify the merge and required tests, document remaining limitations, link proof in the issue, and confirm its final state. A PR may land while a larger issue stays open. Close a milestone gate only after [its evidence](acceptance-gates.md) and sign-off are complete.

For repo changes, [development checks](../../../development.md) cover local verification. Quote results rather than including credentials, private user data, or unredacted system paths in a public PR.
