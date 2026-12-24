//! Packed themes and a core over a real store, for the tests that install.

#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::sync::Arc;

use glint_core::offline_operation;
use glint_installer::Installer;
use glint_ipc::{
    Control, CoreSnapshot, GlintRequest, Hub, IpcError, ResponseBody, ServerHandle, ServerOptions,
    serve,
};
use glint_storage::GlintPaths;
use serde_json::{Value, json};

/// Write the theme `id`, which may show its panel and wants `permissions` too, to
/// `dir`.
pub fn write_theme(dir: &Path, id: &str, version: &str, permissions: &[&str]) {
    let permissions = [&["surface.panel"], permissions].concat();
    fs::create_dir_all(dir.join("dist/panel")).unwrap();
    let manifest = json!({
        "schemaVersion": 1, "kind": "theme", "id": id, "name": id, "version": version,
        "author": { "name": "Fixture" }, "license": "MIT",
        "compatibility": { "glint": "*", "platforms": ["windows", "linux", "macos"] },
        "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
        "optionalCapabilities": permissions,
        "surfaces": { "panel": { "entry": "dist/panel/index.html" } }
    });
    fs::write(dir.join("glint.json"), manifest.to_string()).unwrap();
    fs::write(dir.join("dist/panel/index.html"), "<!doctype html><p>x</p>").unwrap();
}

/// That theme as a `.glint`, and its lowercase hexadecimal SHA-256.
pub fn packed(id: &str, version: &str, permissions: &[&str]) -> (Vec<u8>, String) {
    let work = tempfile::tempdir().unwrap();
    write_theme(&work.path().join("theme"), id, version, permissions);
    let archive = work.path().join("theme.glint");
    let done = glint_package::pack_directory(&work.path().join("theme"), &archive).unwrap();
    (fs::read(archive).unwrap(), done.sha256_hex())
}

/// One theme in a `registry.json`.
pub fn entry(id: &str, name: &str, version: &str, path: &str, sha256: &str) -> Value {
    json!({
        "id": id, "kind": "theme", "name": name, "version": version, "path": path,
        "preview": format!("previews/{id}.png"), "platforms": ["windows", "linux", "macos"],
        "integrity": format!("sha256:{sha256}"),
    })
}

/// A PNG of `width` x 1 grey pixels.
pub fn png(width: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, 1);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![9; width as usize]).unwrap();
    writer.finish().unwrap();
    file
}

/// Does what the core does, on the store itself.
struct Store(GlintPaths);

impl Control for Store {
    fn shutdown(&self) -> Result<bool, IpcError> {
        panic!("only on the user's word");
    }

    fn operate(&self, request: &GlintRequest) -> Result<ResponseBody, IpcError> {
        offline_operation(&mut Installer::open(&self.0).unwrap(), request)
    }
}

/// A core for `paths` until the answer is dropped or stopped.
pub fn core(paths: &GlintPaths) -> ServerHandle {
    serve(
        paths,
        Arc::new(Hub::new(CoreSnapshot::new(1))),
        Arc::new(Store(paths.clone())),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap()
}
