//! Synthetic themes and homes for the profile tests. Everything is
//! generated in temporary directories; nothing touches the network or the
//! real desktop.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use glint_daemon::{Daemon, DaemonService, ThemeSelection};
use glint_installer::Installer;
use glint_platform::mock::MockAdapter;
use glint_platform::{Availability, Capability, CapabilityId, IntegrationEffect};
use glint_schema::{Profile, parse_profile};
use glint_sources::{LocalSource, PackageSource, ThemeSource};
use glint_storage::GlintPaths;

pub const MONO: &str = "dev.example.mono";
pub const GLASS: &str = "dev.example.glassdock";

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

    /// Install a theme with one entry document per surface, all required
    /// capabilities as given. Returns the store digest.
    pub fn install(&self, id: &str, version: &str, surfaces: &[&str], required: &[&str]) -> String {
        let dir = self.tmp.path().join(format!("src-{id}-{version}"));
        write_theme(&dir, id, version, surfaces, required);
        let mut installer = Installer::open(&self.paths).unwrap();
        let staged = LocalSource::new()
            .stage(
                &ThemeSource::LocalDirectory { path: dir },
                &installer.staging_root(),
            )
            .unwrap();
        installer
            .install(staged.candidate, staged.origin)
            .unwrap()
            .digest
    }

    /// Pack a theme that may ask for `optional` capabilities, as a server
    /// would offer it. Returns the archive.
    pub fn pack(&self, id: &str, version: &str, surfaces: &[&str], optional: &[&str]) -> PathBuf {
        let dir = self.tmp.path().join(format!("src-{id}-{version}"));
        write_theme(&dir, id, version, surfaces, &[]);
        let path = dir.join("glint.json");
        let manifest = fs::read_to_string(&path).unwrap().replace(
            "\"requiredCapabilities\": []",
            &format!("\"optionalCapabilities\": {optional:?}"),
        );
        fs::write(path, manifest).unwrap();
        let archive = self.tmp.path().join(format!("{id}-{version}.glint"));
        glint_package::pack_directory(&dir, &archive).unwrap();
        archive
    }

    /// `mono` (panel and dock) and `glassdock` (dock and panel) installed.
    pub fn install_mix(&self) -> (String, String) {
        (
            self.install(MONO, "1.0.0", &["panel", "dock"], &[]),
            self.install(GLASS, "1.1.0", &["dock", "panel"], &[]),
        )
    }
}

pub fn write_theme(dir: &Path, id: &str, version: &str, surfaces: &[&str], required: &[&str]) {
    let quoted = |values: &[&str]| {
        values
            .iter()
            .map(|value| format!("\"{value}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let entries: Vec<String> = surfaces
        .iter()
        .map(|surface| format!(r#""{surface}": {{ "entry": "{id}/{surface}.html" }}"#))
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
        quoted(required),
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

pub fn boot(daemon: &mut Daemon, paths: &GlintPaths) -> ThemeSelection {
    daemon.open_state(paths).unwrap();
    daemon.resolve_config().unwrap();
    daemon.discover_capabilities().unwrap();
    daemon.select_theme().unwrap()
}

/// Change a read-only file of a store entry, as malware or a disk error
/// would.
pub fn tamper(path: &Path) {
    let entry = path
        .ancestors()
        .find(|dir| dir.parent().is_some_and(|parent| parent.ends_with("store")))
        .unwrap();
    glint_package::unseal_package_dir(entry).unwrap();
    fs::write(path, "<!doctype html><html><body>tampered</body></html>").unwrap();
}

/// Put a directory in place of a file, so that reading it fails.
pub fn make_unreadable(path: &Path) {
    tamper(path);
    fs::remove_file(path).unwrap();
    fs::create_dir(path).unwrap();
}

/// `(surface, entry document)` of every presented surface.
pub fn presented(selection: &ThemeSelection) -> Vec<(&str, &str)> {
    selection
        .surfaces
        .iter()
        .map(|surface| (surface.id.as_str(), surface.entrypoint.as_str()))
        .collect()
}
