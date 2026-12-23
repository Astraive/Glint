//! Shared test harness (QA-001): an isolated [`Sandbox`], a [`FakeHost`]
//! instead of the desktop and a [`FakeClock`] instead of the wall clock.
//!
//! Conventions and the definition of done are in `tests/README.md`.

#![forbid(unsafe_code)]

pub mod fuzz_checks;
pub mod process;
#[path = "../../crates/glint-package/tests/support/remove_packages.rs"]
mod remove_packages;

use std::fs;
use std::path::{Path, PathBuf};

use glint_core::{Daemon, GlintPaths, HeadlessBackend, Runtime, RuntimeOptions, Shell};
use glint_platform::mock::MockAdapter;
use glint_platform::{Availability, Capability, CapabilityId, IntegrationEffect};

pub use glint_storage::FakeClock;

/// The repository's `tests/` directory.
pub fn tests_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// A theme directory that installs and activates without any capability.
pub fn installable_theme() -> PathBuf {
    tests_dir().join("package-fixtures/installable-panel")
}

/// One test's private directory tree, removed when dropped:
///
/// - `home/` is `GLINT_HOME`, the only place Glint may write;
/// - `work/` is the current directory of spawned commands;
/// - `user/` stands in for the user's own directories and must stay empty.
pub struct Sandbox {
    tmp: tempfile::TempDir,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        remove_packages::remove_packages(&self.home().join("data"));
    }
}

impl Sandbox {
    /// A fresh, empty sandbox.
    #[expect(clippy::new_without_default, reason = "creates directories")]
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["home", "work", "user"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        Self { tmp }
    }

    /// `GLINT_HOME`.
    pub fn home(&self) -> PathBuf {
        self.tmp.path().join("home")
    }

    /// Scratch space for the test itself.
    pub fn work(&self) -> PathBuf {
        self.tmp.path().join("work")
    }

    /// The stand-in for the user's own directories.
    pub fn user(&self) -> PathBuf {
        self.tmp.path().join("user")
    }

    /// Glint's paths under [`home`](Self::home).
    pub fn paths(&self) -> GlintPaths {
        GlintPaths::under_root(self.home()).unwrap()
    }

    /// Panics if anything was written next to `home/` and `work/`, or into
    /// the user's directories.
    pub fn assert_contained(&self) {
        let names = |dir: &Path| -> Vec<_> {
            let mut names: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(self.tmp.path()), ["home", "user", "work"]);
        let mut user = names(&self.user());
        if cfg!(windows) {
            // Windows itself makes this folder for a process that asks its
            // shell something, as capability discovery does (CAP-007). A real
            // profile always has it. Nothing of Glint belongs there, and above
            // all nothing that Windows would start.
            user.retain(|name| name != "Microsoft");
            assert_foreign(&self.user().join("Microsoft"));
        }
        assert_eq!(user, [""; 0], "files in the user's home");
    }
}

/// Panics if anything below `dir` is in the Start menu, which holds the folder
/// of programs started at sign-in, or is named after Glint.
fn assert_foreign(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        assert!(
            !["start menu", "startup", "glint"]
                .iter()
                .any(|word| name.contains(word)),
            "{} in the user's home",
            entry.path().display()
        );
        if entry.file_type().unwrap().is_dir() {
            assert_foreign(&entry.path());
        }
    }
}

/// A desktop that exists only in memory. The adapter and the surface backend
/// are shared handles, so a test keeps them to change the host (revoke a
/// permission, fail a surface) and to look at what Glint did.
pub struct FakeHost {
    /// What capability discovery finds.
    pub adapter: MockAdapter,
    /// The surfaces Glint opened.
    pub surfaces: HeadlessBackend,
}

impl FakeHost {
    /// A host that supports exactly these capabilities.
    pub fn supporting(capabilities: &[&str]) -> Self {
        let adapter = MockAdapter::new("fake-host");
        for id in capabilities {
            adapter.set(Capability::new(
                CapabilityId::parse(id).unwrap(),
                Availability::Supported,
                IntegrationEffect::GlintOwnedUi,
            ));
        }
        Self {
            adapter,
            surfaces: HeadlessBackend::new(),
        }
    }

    /// The real core on this host, over the sandbox's state; not started.
    pub fn core(&self, sandbox: &Sandbox) -> Runtime<Daemon, Shell<HeadlessBackend>> {
        Runtime::new(
            Daemon::new(self.adapter.clone()),
            Shell::new(self.surfaces.clone()),
            RuntimeOptions::with_paths(sandbox.paths()),
        )
    }
}
