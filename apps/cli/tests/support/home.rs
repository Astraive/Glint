//! A temporary `GLINT_HOME` with a workspace, driven through the real binary.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::remove_packages::remove_packages;
use super::schema;

pub struct Home {
    tmp: tempfile::TempDir,
}

impl Drop for Home {
    fn drop(&mut self) {
        remove_packages(&self.root().join("data"));
    }
}

impl Home {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("home")).unwrap();
        fs::create_dir(tmp.path().join("work")).unwrap();
        Self { tmp }
    }

    /// The `GLINT_HOME` directory.
    pub fn root(&self) -> PathBuf {
        self.tmp.path().join("home")
    }

    /// A directory outside `GLINT_HOME` for source files; the CLI runs here.
    pub fn work(&self) -> PathBuf {
        self.tmp.path().join("work")
    }

    /// Run `glint ARGS --json`, check the exit code and the envelope schema,
    /// and return the envelope.
    pub fn json(&self, args: &[&str], expected_exit: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(args)
            .arg("--json")
            .env("GLINT_HOME", self.root())
            .current_dir(self.work())
            .output()
            .expect("run glint");
        let stdout = String::from_utf8(output.stdout).expect("UTF-8 stdout");
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "glint {args:?}\n{stdout}"
        );
        let envelope: Value = serde_json::from_str(&stdout).expect("one JSON document");
        let errors = schema::validate(&output_schema(), &envelope);
        assert!(errors.is_empty(), "glint {args:?}: {errors:#?}\n{stdout}");
        envelope
    }

    /// The `data` of a successful call, checked against `$defs/data/<shape>`.
    pub fn data(&self, args: &[&str], shape: &str) -> Value {
        let data = self.json(args, 0)["data"].clone();
        let errors = schema::validate_at(&output_schema(), &format!("#/$defs/data/{shape}"), &data);
        assert!(errors.is_empty(), "glint {args:?}: {errors:#?}\n{data:#}");
        data
    }

    /// Everything a refused import must leave alone: the inventory, the
    /// active theme and the stored files with their content, and an empty
    /// staging directory.
    pub fn state(&self) -> Value {
        let list = self.json(&["theme", "list"], 0);
        let mut files = Vec::new();
        for dir in ["store", "staging", "trash"] {
            list_files(&self.root().join("data").join(dir), &mut files);
        }
        files.sort();
        serde_json::json!({
            "packages": list["data"]["packages"],
            "active": list["data"]["active"],
            "files": files,
        })
    }
}

fn output_schema() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/glint-cli-output-v1.schema.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn list_files(dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.push(path.display().to_string());
            list_files(&path, out);
        } else {
            let hash = crc32fast::hash(&fs::read(&path).unwrap());
            out.push(format!("{} {hash:08x}", path.display()));
        }
    }
}
