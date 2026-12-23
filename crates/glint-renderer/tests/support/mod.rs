//! Two synthetic themes that went through the real reader and installer.
//! Generated in a temporary directory; nothing touches the network.

#![allow(dead_code)]

#[path = "../../../glint-package/tests/support/remove_packages.rs"]
mod remove_packages;

use std::fs;

use glint_installer::{InstalledPackage, Installer};
use glint_renderer::AssetOrigin;
use glint_sources::{LocalSource, PackageSource, ThemeSource};
use glint_storage::GlintPaths;

const TOKENS: &str = include_str!("../../../../tests/package-fixtures/tokens/base.json");

pub const ENTRY: &str = "dist/panel/index.html";
pub const PAGE: &str = "<!doctype html><title>Fixture</title><script src=\"main.js\"></script>";

pub struct Home {
    tmp: tempfile::TempDir,
    paths: GlintPaths,
}

impl Drop for Home {
    fn drop(&mut self) {
        remove_packages::remove_packages(self.paths.data_dir());
    }
}

impl Home {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
        Self { tmp, paths }
    }

    /// Installs a theme with the given extra files and returns the release.
    pub fn install(&self, id: &str, extra: &[(&str, &str)]) -> InstalledPackage {
        let source = self.tmp.path().join(id);
        let manifest = format!(
            r#"{{
  "schemaVersion": 1, "kind": "theme", "id": "{id}", "name": "Fixture", "version": "1.0.0",
  "author": {{ "name": "Fixture Author" }}, "license": "MIT",
  "compatibility": {{ "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] }},
  "renderer": {{ "kind": "glint-web", "entrypointVersion": 1 }},
  "optionalCapabilities": ["surface.panel"],
  "tokens": "theme/tokens.json",
  "surfaces": {{ "panel": {{ "entry": "{ENTRY}" }} }}
}}"#
        );
        let files = [
            ("glint.json", manifest.as_str()),
            ("theme/tokens.json", TOKENS),
            (ENTRY, PAGE),
        ];
        for (name, content) in files.iter().chain(extra) {
            let path = source.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let mut installer = Installer::open(&self.paths).unwrap();
        let staged = LocalSource::new()
            .stage(
                &ThemeSource::LocalDirectory { path: source },
                &installer.staging_root(),
            )
            .unwrap();
        installer.install(staged.candidate, staged.origin).unwrap()
    }
}

pub fn open(package: &InstalledPackage) -> AssetOrigin {
    AssetOrigin::open(&package.digest, &package.archive_path, &package.path).unwrap()
}
