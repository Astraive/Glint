# Acceptance gates

A gate is a dated acceptance decision on the named milestone, not an implementation epic or an aggregation of green PRs. Start from the [milestone's gate issue](../planning/milestones.md) and the [platform test matrix](../../../quality/test-matrix.md). A review should answer what passed, on which exact revision and environment, and what is still not run.

| Evidence | Minimum receipt |
| --- | --- |
| Candidate identity | Source revision and, for packaged artifacts, checksums and pinned versions. |
| Scope | Gate criterion, delivered functionality and boundaries, expected result, and linked implementation PRs. |
| Verification | Exact command or manual procedure, actual result, artifact/log link, and all relevant OS builds, desktop sessions/compositors, hardware and monitor/GPU details for native claims. |
| Failure disposition | Fail, not run, not applicable, or an explicitly approved non-security exception with owner and follow-up. No unresolved P0, security or destructive-data failure may pass. |
| Decision | Named responsible owner and independent evidence review when available; any limitation or verifier conflict recorded. Dated pass/no-go and precise support scope. |

[QA-M4](https://github.com/Astraive/Glint/issues/263) requires more than a working catalog view: offline behavior and independent sources, provenance and permissions at update, and revert evidence also matter. A hosted compile, unit fixture, source document or closed issue cannot stand in for the required native check. Keep missing evidence visible and defer the gate where appropriate.
