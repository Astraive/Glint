//! Read-only diagnostics, redacted by default (CLI-003): what `glint doctor`
//! and `glint status` print and what the manager shows on its Integrations,
//! Settings and welcome pages, so both always say the same.
//!
//! Nothing here changes state. The core is asked over IPC with read
//! requests only (`get-snapshot`); the state database is opened
//! read-only and only when it exists; the installer is never opened, so no
//! recovery runs and no lock is taken. Sensitive values (the user name,
//! home and Glint paths, the computer name) are replaced by placeholders
//! unless the caller asks for them after the user confirmed it (see
//! [`Redactor`]). SSIDs, window titles, tokens and the environment are
//! never collected at all, and nothing is sent anywhere.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod redact;
mod report;

pub use glint_renderer::Engine;
pub use redact::Redactor;
pub use report::{Findings, WaylandRegistry, WebView, doctor, status, support_bundle};

/// Version of the CLI's JSON envelope and of the report in it. Bumped only on
/// an incompatible change.
pub const OUTPUT_SCHEMA_VERSION: u32 = 1;
