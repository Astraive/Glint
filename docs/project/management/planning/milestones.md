# Milestones

Glint's application milestones use native GitHub milestones M0–M5. The [registry](../../../../.github/project-management/milestones.json) defines scope, gate, entry and exit conditions; the issue and attached verified evidence determine whether a gate is accepted.

| Milestone | Delivery boundary | Gate |
| --- | --- | --- |
| M0 · Foundation & Feasibility | Repository foundation and written renderer/host feasibility decision with real evidence. | [QA-M0](https://github.com/Astraive/Glint/issues/29) |
| M1 · Core Package & Safe Preview | Package round-trip and validation, provenance, rollback, offline CLI and safe fallback. | [QA-M1](https://github.com/Astraive/Glint/issues/218) |
| M2 · Programmable Surface Runtime | Surface contracts, restricted renderer, scoped bridge, SDK and creator tooling. | [QA-M2](https://github.com/Astraive/Glint/issues/261) |
| M3 · Platform Shell Integration | Native shell work and support matrix limited to tested combinations. | [QA-M3](https://github.com/Astraive/Glint/issues/256) |
| M4 · Official Library & Open Distribution | Discovery and update integration, provenance and rollback, offline behavior and independent sources. | [QA-M4](https://github.com/Astraive/Glint/issues/263) |
| M5 · Power-User & Ecosystem | Profile/monitor composition, additional platform adapters, performance and accessibility evidence, extension decision. | [QA-M5](https://github.com/Astraive/Glint/issues/262) |

A milestone target maturity is not a Git tag or release. Leave dates unset unless a maintainer sets a real schedule. Review dependencies and the gate before changing a milestone's scope, and don't close it just because the issue-count bar is full. For tagging, signing and platform release proof, follow the [release process](../../../release-process.md) and [versioning policy](../../../../VERSIONING.md); this handbook does not authorize publishing.
