# Issue dependencies

Use three different relationships. A roadmap or epic **contains** work, a hard prerequisite **blocks** exactly the work that cannot advance, and a related issue is **context**. Being in the same milestone, using the same area, or being on the same Project does not create a hard blocker.

- Put direct hard prerequisites under **Depends On** and refer to stable ticket IDs. Once published, use the real issue URL and verify the native blocked-by relation. Keep reverse **Blocks / Unblocks** in agreement.
- Prefer a precise contract or acceptance ticket over a whole roadmap or epic. Do not add redundant transitive edges or create cycles. Split work that is independently testable rather than holding it behind an unrelated prerequisite.
- A prerequisite marked closed without its required test or approval is not verified. For native claims, confirm the specific platform tuple and receipt. Where a necessary artifact or decision has no suitable published issue yet, record the blocker in the body and do not mark Ready.
- Some application tasks depend on a catalog deliverable outside this repo. [QA-M4](https://github.com/Astraive/Glint/issues/263) separates its application tasks from the [catalog release prerequisite](https://github.com/Astraive/glint-library/issues/40); use a link to that single owner, not a copy of the other repository's backlog.

The [external validator](../../../backlog-validation.md) checks direct, acyclic links and parent relationships. The [publisher](../../../backlog-publication.md) reconciles published relationships for an authorized batch; it is not a reason to rewrite existing issue history.
