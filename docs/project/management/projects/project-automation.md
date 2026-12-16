# Project automation

The existing setup tool and publisher have separate jobs. See [GitHub setup](../../../github-setup.md) for infrastructure audit and [backlog publication](../../../backlog-publication.md) for ticket publication; neither is a routine enable-all button.

1. **Inventory first.** Under an authorized account, confirm identity, project owner/repository links, labels, milestones and issue state. Compare the live board with the tracked definition. List pending or manual-only settings rather than assuming success.
2. **Validate and reconcile.** Validate the external backlog without network writes. Use the documented offline preview and read-only remote audit before an authorized named batch. Do not copy issue records or the external ledger into Git.
3. **Preserve existing state.** Don't run full infrastructure Apply against an active board just to fix one view. It can replace customized milestone descriptions and is broader than a board edit. The publisher also has a preservation-focused append-only mode, with an explicit scope and identity check; reconcile ambiguous writes against its ledger rather than retrying blindly.
4. **Audit native workflows separately.** In Project settings record which auto-add filters and item workflows are active and whether they match the application repo. The tracked schema alone doesn't prove that any native auto-add, status auto-close, or label-to-field sync is enabled. Do not let a generic merged/closed event certify a gate or change a protected issue.

For a verified sync, count matching issue records and sample their actual values and relationships. Distinguish configured, manually verified, unsupported, and not run. Review the [verification limitations](../../../github-setup.md#verification-and-limitations) before declaring any automated audit complete.
