// @glint/types: shared Glint TypeScript types. Surface types are generated
// from crates/glint-surfaces (SRF-001; the format is PROPOSED). Capability
// types are generated from the frozen v1 capability registry in
// crates/glint-platform (CAP-005). Installer failures are generated from the
// error taxonomy in crates/glint-installer (INS-006).

export * from "./capabilities.ts";
export * from "./surfaces.ts";
export * from "./events.ts";
export * from "./installer-failures.ts";
export * from "./availability.ts";
