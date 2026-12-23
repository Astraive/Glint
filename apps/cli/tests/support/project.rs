//! A theme somebody starts with `glint theme create`, in a folder where Node.js
//! finds React and Vite.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The folder of a new theme; removed at the end.
pub struct Project {
    folder: tempfile::TempDir,
    name: String,
}

impl Project {
    /// `glint theme create NAME --template TEMPLATE` in a folder of its own.
    pub fn new(name: &str, template: &str) -> Self {
        Self::inside(tempfile::tempdir().unwrap(), name, template)
    }

    /// The same below `packages/theme-build`, whose locked packages stand in for
    /// what `npm install` would download. The SDK and the build tool are the
    /// theme's own copies.
    pub fn with_packages(name: &str, template: &str) -> Self {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/theme-build/.tests");
        fs::create_dir_all(&tests).unwrap();
        let project = Self::inside(tempfile::tempdir_in(&tests).unwrap(), name, template);
        for package in ["sdk", "theme-build"] {
            copy(
                &project.path().join(format!("vendor/glint-{package}")),
                &project
                    .path()
                    .join(format!("node_modules/@glint/{package}")),
            );
        }
        project
    }

    fn inside(folder: tempfile::TempDir, name: &str, template: &str) -> Self {
        let project = Self {
            folder,
            name: name.to_owned(),
        };
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(["theme", "create", name, "--template", template])
            .current_dir(project.folder.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        project
    }

    pub fn path(&self) -> PathBuf {
        self.folder.path().join(&self.name)
    }

    pub fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path().join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
    }

    pub fn write(&self, file: &str, text: &str) {
        let path = self.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn json_file(&self, file: &str) -> Value {
        serde_json::from_str(&self.read(file)).unwrap()
    }

    /// `glint theme ARGS --json` in the theme's folder; `path` replaces `PATH`.
    pub fn theme(&self, args: &[&str], path: Option<&Path>, exit: i32) -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_glint"));
        command
            .arg("theme")
            .args(args)
            .arg("--json")
            .current_dir(self.path());
        if let Some(path) = path {
            command.env("PATH", path);
        }
        envelope(&command.output().unwrap(), exit, args)
    }
}

fn envelope(output: &Output, exit: i32, args: &[&str]) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(exit), "{args:?}\n{stdout}");
    serde_json::from_str(&stdout).unwrap()
}

/// Every file below `folder`, relative and with `/`.
pub fn files(folder: &Path) -> Vec<String> {
    fn walk(folder: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                walk(&entry.path(), &format!("{name}/"), out);
            } else {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(folder, "", &mut out);
    out.sort();
    out
}

fn copy(from: &Path, to: &Path) {
    for file in files(from) {
        let target = to.join(&file);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(from.join(&file), target).unwrap();
    }
}
