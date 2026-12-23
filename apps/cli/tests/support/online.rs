//! The real binary against a server on this computer that stands in for GitHub.
//! The including test has `glint-sources`' test server as `crate::remote`.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use glint_package::pack_directory;
use serde_json::{Value, json};

use crate::remote::repository::{Entry, FILE};
use crate::remote::{Internet, ROOT, Reply};
use crate::support::home::Home;
use crate::support::schema;

pub const OK: i32 = 0;

pub const PROXY_VARIABLES: [&str; 8] = [
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "NO_PROXY",
    "no_proxy",
];

/// `glint ARGS --json` with every request sent to `proxy`.
pub fn run(
    home: &Home,
    proxy: &str,
    root: &Path,
    args: &[&str],
    expected_exit: i32,
    shape: Option<&str>,
) -> Value {
    let (exit, envelope) = call(home, proxy, root, args, shape);
    assert_eq!(exit, expected_exit, "glint {args:?}\n{envelope:#}");
    envelope
}

/// [`run`] for a command that may end either way: its exit code too.
pub fn call(
    home: &Home,
    proxy: &str,
    root: &Path,
    args: &[&str],
    shape: Option<&str>,
) -> (i32, Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_glint"));
    for name in PROXY_VARIABLES {
        command.env_remove(name);
    }
    // Glint never needs a program for this (SRC-003): where only `PATH` could
    // find one, there is none. Windows keeps its own tools there.
    if cfg!(target_os = "linux") {
        command.env("PATH", "/none");
    }
    let output = command
        .args(args)
        .arg("--json")
        .env("GLINT_HOME", home.root())
        .env("HTTPS_PROXY", proxy)
        .env("SSL_CERT_FILE", root)
        .current_dir(home.work())
        .output()
        .expect("run glint");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let envelope: Value = serde_json::from_str(&stdout).expect("one JSON document");
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/glint-cli-output-v1.schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let mut errors = schema::validate(&schema, &envelope);
    if let Some(shape) = shape {
        errors.extend(schema::validate_at(
            &schema,
            &format!("#/$defs/data/{shape}"),
            &envelope["data"],
        ));
    }
    assert!(errors.is_empty(), "glint {args:?}: {errors:#?}\n{stdout}");
    (output.status.code().expect("an exit code"), envelope)
}

pub const RAW: &str = "raw.githubusercontent.com";
pub const HASH_MISMATCH: i32 = 11;
pub const INVALID_PACKAGE: i32 = 4;

pub struct Fixture {
    pub home: Home,
    pub internet: Internet,
    pub root: PathBuf,
}

/// A packed theme, and its lowercase hexadecimal SHA-256.
pub fn theme(home: &Home, id: &str, version: &str) -> (Vec<u8>, String) {
    theme_that_may(home, id, version, &["surface.panel"])
}

pub fn theme_that_may(
    home: &Home,
    id: &str,
    version: &str,
    permissions: &[&str],
) -> (Vec<u8>, String) {
    let dir = home.work().join(format!("{id}-{version}"));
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
    let archive = home.work().join(format!("{id}-{version}.glint"));
    let packed = pack_directory(&dir, &archive).unwrap();
    (fs::read(archive).unwrap(), packed.sha256_hex())
}

/// The files of a packed [`theme`], for a Git repository.
pub fn files(home: &Home, base: &str, id: &str, version: &str) -> Vec<Entry> {
    let dir = home.work().join(format!("{id}-{version}"));
    ["glint.json", "dist/panel/index.html"]
        .into_iter()
        .map(|file| {
            let content = fs::read(dir.join(file)).unwrap();
            (FILE, format!("{base}{file}"), content)
        })
        .collect()
}

pub fn entry(id: &str, name: &str, version: &str, path: &str, sha256: &str) -> Value {
    json!({
        "id": id, "kind": "theme", "name": name, "version": version, "path": path,
        "preview": "previews/it.png", "platforms": ["windows", "linux", "macos"],
        "integrity": format!("sha256:{sha256}"),
    })
}

pub fn index(name: &str, packages: &[Value]) -> Reply {
    let index = json!({
        "schemaVersion": 1, "registryId": name, "name": name, "packages": packages,
    });
    Reply::tagged(index.to_string(), name)
}

impl Fixture {
    /// The official library with one theme, Mono 1.0.0.
    pub fn new() -> (Self, String) {
        let home = Home::new();
        let internet = Internet::new();
        let root = home.work().join("root.pem");
        fs::write(&root, ROOT).unwrap();
        let (archive, sha256) = theme(&home, "official.mono", "1.0.0");
        let library = format!("{RAW}/Astraive/glint-library/main");
        let mono = "themes/mono-1.0.0.glint";
        internet.serve(
            &format!("{library}/registry.json"),
            index(
                "official",
                &[entry("official.mono", "Mono", "1.0.0", mono, &sha256)],
            ),
        );
        internet.serve(&format!("{library}/{mono}"), Reply::body(archive));
        let fixture = Self {
            home,
            internet,
            root,
        };
        (fixture, sha256)
    }

    pub fn glint(&self, args: &[&str], exit: i32, shape: Option<&str>) -> Value {
        let proxy = self.internet.proxy();
        run(&self.home, &proxy, &self.root, args, exit, shape)
    }

    pub fn error(&self, args: &[&str], exit: i32) -> String {
        let envelope = self.glint(args, exit, None);
        envelope["error"]["code"].as_str().unwrap().to_owned()
    }

    /// A refused command: its exit code and its error.
    pub fn refused(&self, args: &[&str]) -> (i32, Value) {
        let proxy = self.internet.proxy();
        let (exit, envelope) = call(&self.home, &proxy, &self.root, args, None);
        assert_ne!(exit, OK, "glint {args:?}\n{envelope:#}");
        (exit, envelope["error"].clone())
    }
}
