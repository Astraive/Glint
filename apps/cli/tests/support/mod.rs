//! Shared helpers for the CLI integration tests.

pub mod daemon;
pub mod home;
#[path = "../../../../crates/glint-package/tests/support/remove_packages.rs"]
pub mod remove_packages;
pub mod project;
pub mod schema;
