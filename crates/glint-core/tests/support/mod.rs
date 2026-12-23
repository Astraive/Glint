//! Synthetic themes, hosts and runtimes for the profile tests. Everything
//! is generated in temporary directories; surfaces and native preferences
//! are in-memory fakes, never the real desktop.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use glint_core::{
    ApplyRequest, ApplyTarget, Daemon, GlintPaths, HeadlessBackend, LifecycleEvent, Runtime,
    RuntimeOptions, Shell, ShutdownReason, ThemeOperation, ThemeOutcome,
};
use glint_daemon::ThemeSelection;
use glint_installer::{NativeAdapter, NativeError, NativeErrorKind, RestoreSemantics};
use glint_platform::mock::MockAdapter;
use glint_platform::{Availability, Capability, CapabilityId, IntegrationEffect};
use glint_schema::{Profile, parse_profile};

pub const MONO: &str = "dev.example.mono";
pub const GLASS: &str = "dev.example.glassdock";
pub const SHOWN: &[&str] = &["surface.panel", "surface.dock"];

pub type TestRuntime = Runtime<Daemon, Shell<HeadlessBackend>>;

pub struct Home {
    pub tmp: tempfile::TempDir,
    pub paths: GlintPaths,
}

impl Home {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
        Self { tmp, paths }
    }

    /// A runtime over the real daemon, `daemon`'s adapters and `backend`.
    pub fn runtime(&self, daemon: Daemon, backend: &HeadlessBackend) -> TestRuntime {
        Runtime::new(
            daemon,
            Shell::new(backend.clone()),
            RuntimeOptions::with_paths(self.paths.clone()),
        )
    }

    /// Import a synthetic theme through the running core; its digest.
    pub fn import(
        &self,
        runtime: &mut TestRuntime,
        id: &str,
        version: &str,
        surfaces: &[&str],
        required: &[&str],
    ) -> String {
        let source = tempfile::tempdir_in(self.tmp.path()).unwrap();
        let dir = source.path().join("theme");
        write_theme(&dir, id, version, surfaces, required);
        let report = runtime
            .perform(ThemeOperation::Import {
                path: dir,
                reviewed: None,
                origin: None,
            })
            .unwrap();
        let ThemeOutcome::Imported { imported, .. } = report.outcome else {
            panic!("import outcome");
        };
        imported.package.digest
    }

    /// Boot once, import `mono` and `glassdock`, activate the mixed profile
    /// and shut down. Returns the digests.
    pub fn activate_mix(&self) -> (String, String) {
        let backend = HeadlessBackend::new();
        let mut runtime = self.runtime(Daemon::new(host(SHOWN)), &backend);
        runtime.start().unwrap();
        let mono = self.import(&mut runtime, MONO, "1.0.0", &["panel", "dock"], &[]);
        let glass = self.import(&mut runtime, GLASS, "1.1.0", &["dock"], &[]);
        runtime
            .apply_profile(profile_request(mix()), &mut |_| false)
            .unwrap();
        assert!(
            runtime
                .shutdown(ShutdownReason::Requested)
                .unwrap()
                .is_clean()
        );
        (mono, glass)
    }

    pub fn store_file(&self, digest: &str, file: &[&str]) -> std::path::PathBuf {
        file.iter().fold(
            self.paths.store_dir().join(digest).join("root"),
            |path, part| path.join(part),
        )
    }

    pub fn lock_text(&self, profile: &str) -> String {
        fs::read_to_string(self.paths.profile_dir(profile).join("profile.lock")).unwrap()
    }
}

pub fn profile_request(profile: Profile) -> ApplyRequest {
    ApplyRequest::new(ApplyTarget::Profile(Box::new(profile)))
}

pub fn write_theme(dir: &Path, id: &str, version: &str, surfaces: &[&str], required: &[&str]) {
    let required: Vec<String> = required.iter().map(|id| format!("\"{id}\"")).collect();
    let entries: Vec<String> = surfaces
        .iter()
        .map(|surface| {
            let behavior = if *surface == "panel" {
                r#", "behavior": { "reserveWorkArea": true }"#
            } else {
                ""
            };
            format!(r#""{surface}": {{ "entry": "{id}/{surface}.html"{behavior} }}"#)
        })
        .collect();
    let manifest = format!(
        r#"{{
  "schemaVersion": 1,
  "kind": "theme",
  "id": "{id}",
  "name": "Fixture {id}",
  "version": "{version}",
  "author": {{ "name": "Fixture Author" }},
  "license": "MIT",
  "compatibility": {{ "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] }},
  "renderer": {{ "kind": "glint-web", "entrypointVersion": 1 }},
  "requiredCapabilities": [{}],
  "surfaces": {{ {} }}
}}"#,
        required.join(", "),
        entries.join(", ")
    );
    fs::create_dir_all(dir.join(id)).unwrap();
    fs::write(dir.join("glint.json"), manifest).unwrap();
    for surface in surfaces {
        fs::write(
            dir.join(id).join(format!("{surface}.html")),
            format!("<!doctype html><html><head></head><body>{id} {surface}</body></html>"),
        )
        .unwrap();
    }
}

/// Base `mono`, dock from `glassdock`.
pub fn mix() -> Profile {
    parse_profile(&format!(
        r#"{{
  "schemaVersion": 1, "id": "work", "name": "Work",
  "baseTheme": {{ "id": "{MONO}", "version": "1.0.0" }},
  "surfaces": {{ "dock": {{ "theme": "{GLASS}", "version": "1.1.0" }} }}
}}"#
    ))
    .unwrap()
}

/// A host that offers exactly these capabilities.
pub fn host(capabilities: &[&str]) -> MockAdapter {
    capabilities
        .iter()
        .fold(MockAdapter::new("test"), |adapter, id| {
            adapter.with(Capability::new(
                CapabilityId::parse(id).unwrap(),
                Availability::Supported,
                IntegrationEffect::GlintOwnedUi,
            ))
        })
}

/// Change a read-only file of a store entry.
pub fn tamper(path: &Path) {
    let entry = path
        .ancestors()
        .find(|dir| dir.parent().is_some_and(|parent| parent.ends_with("store")))
        .unwrap();
    glint_package::unseal_package_dir(entry).unwrap();
    fs::write(path, "<!doctype html><html><body>tampered</body></html>").unwrap();
}

/// `(surface, entry document)` of every selected surface.
pub fn entries(selection: &ThemeSelection) -> Vec<(&str, &str)> {
    selection
        .surfaces
        .iter()
        .map(|surface| (surface.id.as_str(), surface.entrypoint.as_str()))
        .collect()
}

/// `(code, message)` of every warning so far.
pub fn warnings(events: &[LifecycleEvent]) -> Vec<(&'static str, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            LifecycleEvent::Warning { code, message, .. } => Some((*code, message.clone())),
            _ => None,
        })
        .collect()
}

/// The fake OS preferences, shared across simulated restarts, and a log of
/// every write.
#[derive(Clone, Default)]
pub struct Os {
    values: Arc<Mutex<BTreeMap<String, String>>>,
    writes: Arc<Mutex<Vec<String>>>,
}

impl Os {
    pub fn with(self, setting: &str, value: &str) -> Self {
        self.values
            .lock()
            .unwrap()
            .insert(setting.to_owned(), value.to_owned());
        self
    }

    pub fn get(&self, setting: &str) -> String {
        self.values
            .lock()
            .unwrap()
            .get(setting)
            .cloned()
            .unwrap_or_default()
    }

    pub fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    fn set(&self, setting: &str, value: &str) {
        self.writes
            .lock()
            .unwrap()
            .push(format!("{setting}={value}"));
        self.values
            .lock()
            .unwrap()
            .insert(setting.to_owned(), value.to_owned());
    }
}

/// A native preference adapter over [`Os`]; `fail` names the setting whose
/// change fails half way.
pub struct Preferences {
    pub os: Os,
    pub fail: Option<&'static str>,
}

impl NativeAdapter for Preferences {
    fn id(&self) -> &str {
        "test.preferences"
    }
    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::REVERSIBLE
    }
    fn snapshot(&mut self, setting: &str) -> Result<String, NativeError> {
        Ok(self.os.get(setting))
    }
    fn apply(&mut self, setting: &str, value: &str) -> Result<(), NativeError> {
        if self.fail == Some(setting) {
            self.os.set(setting, "half-written");
            return Err(NativeError::new(
                NativeErrorKind::PermissionDenied,
                "injected",
            ));
        }
        self.os.set(setting, value);
        Ok(())
    }
    fn restore(&mut self, setting: &str, snapshot: &str) -> Result<(), NativeError> {
        self.os.set(setting, snapshot);
        Ok(())
    }
}
