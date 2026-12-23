//! Makes Git repositories for the tests with the Git program. Glint itself
//! never runs it: `git` is only on the server's side here.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const FILE: &str = "100644";
pub const PROGRAM: &str = "100755";
pub const LINK: &str = "120000";
pub const SUBMODULE: &str = "160000";

pub const MANIFEST: &str = r#"{
  "schemaVersion": 1,
  "kind": "theme",
  "id": "dev.example.midnight",
  "name": "Midnight",
  "version": "1.2.3",
  "author": { "name": "Fixture Author" },
  "license": "MIT",
  "compatibility": { "glint": ">=0.1.0", "platforms": ["windows", "linux", "macos"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
  "requiredCapabilities": ["surface.panel"],
  "surfaces": { "panel": { "entry": "dist/panel/index.html" } }
}"#;

/// The files of a theme, below `base` (empty, or ending with a slash).
pub fn theme(base: &str, page: &str) -> Vec<Entry> {
    vec![
        file(&format!("{base}glint.json"), MANIFEST),
        file(&format!("{base}dist/panel/index.html"), page),
    ]
}

/// Mode, path and content. The content of a submodule is its commit.
pub type Entry = (&'static str, String, Vec<u8>);

pub fn file(path: &str, content: &str) -> Entry {
    (FILE, path.to_owned(), content.as_bytes().to_vec())
}

/// `git` in the repository `dir`, without the settings of the computer.
pub fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .env("GIT_DIR", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join("no-config"))
        .env_remove("GIT_PROTOCOL");
    for role in ["AUTHOR", "COMMITTER"] {
        command
            .env(format!("GIT_{role}_NAME"), "Fixture")
            .env(format!("GIT_{role}_EMAIL"), "fixture@example.invalid")
            .env(format!("GIT_{role}_DATE"), "2026-01-01T00:00:00Z");
    }
    command
}

/// A bare repository with the default branch `main`.
pub struct Repository {
    pub dir: PathBuf,
}

impl Repository {
    pub fn new(dir: PathBuf) -> Self {
        std::fs::create_dir_all(&dir).unwrap();
        let repository = Self { dir };
        repository.run(&["init", "--quiet", "--bare", "--initial-branch=main"], b"");
        // What the large hosts offer. A test can take it back.
        repository.run(&["config", "uploadpack.allowFilter", "true"], b"");
        repository
    }

    /// What `git ARGS` prints, given `input`.
    pub fn run(&self, args: &[&str], input: &[u8]) -> String {
        let mut child = git(&self.dir)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the tests need git");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    pub fn blob(&self, content: &[u8]) -> String {
        self.run(&["hash-object", "-w", "--stdin"], content)
    }

    /// The object ID of a directory with `entries`, whose names nobody checks.
    pub fn tree(&self, entries: &[Entry]) -> String {
        let mut names: Vec<&str> = Vec::new();
        for (_, path, _) in entries {
            let name = path.split('/').next().unwrap();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let mut lines = Vec::new();
        for name in names {
            let inside: Vec<Entry> = entries
                .iter()
                .filter_map(|(mode, path, content)| {
                    let rest = path.strip_prefix(name)?.strip_prefix('/')?;
                    Some((*mode, rest.to_owned(), content.clone()))
                })
                .collect();
            if !inside.is_empty() {
                let id = self.tree(&inside);
                lines.extend(format!("040000 tree {id}\t{name}\0").bytes());
            }
            for (mode, _, content) in entries.iter().filter(|(_, path, _)| path == name) {
                let (kind, id) = if *mode == SUBMODULE {
                    ("commit", String::from_utf8(content.clone()).unwrap())
                } else {
                    ("blob", self.blob(content))
                };
                lines.extend(format!("{mode} {kind} {id}\t{name}\0").bytes());
            }
        }
        self.run(&["mktree", "-z", "--missing"], &lines)
    }

    /// Put a commit with exactly `entries` on `branch`, after the one there,
    /// and return its ID.
    pub fn commit(&self, branch: &str, entries: &[Entry]) -> String {
        self.commit_tree(branch, &self.tree(entries))
    }

    /// The same with a directory that is there already.
    pub fn commit_tree(&self, branch: &str, tree: &str) -> String {
        let name = format!("refs/heads/{branch}");
        let parent = self.run(&["for-each-ref", "--format=%(objectname)", &name], b"");
        let mut args = vec!["commit-tree", tree, "-m", "fixture"];
        if !parent.is_empty() {
            args.extend(["-p", &parent]);
        }
        let commit = self.run(&args, b"");
        self.run(&["update-ref", &name, &commit], b"");
        commit
    }
}
