//! Offline theme workflow (CLI-002): import, list, export, re-import,
//! remove, `theme use` and `safe-mode` through the real binary with a
//! temporary `GLINT_HOME`. Every `--json` document is validated against the
//! envelope and its `$defs/data` shape in
//! `schemas/glint-cli-output-v1.schema.json`.
//!
//! Run with `cargo test -p glint-cli --test cli_roundtrip`.

mod support;
#[path = "../../../crates/glint-package/tests/support/mod.rs"]
mod zip;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use glint_storage::rusqlite::Connection;
use serde_json::{Value, json};
use support::remove_packages::remove_packages;
use support::schema;
use zip::{RawEntry, build_zip, good_entries};

const OK: i32 = 0;
const FAILURE: i32 = 1;
const USAGE: i32 = 2;
const INVALID_PACKAGE: i32 = 4;
const NOT_FOUND: i32 = 7;
const MISSING_CAPABILITY: i32 = 13;
const DEPENDENCY_CONFLICT: i32 = 14;

const TOKENS: &str = include_str!("../../../tests/package-fixtures/tokens/base.json");

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output_schema() -> Value {
    let path = repo_root().join("schemas/glint-cli-output-v1.schema.json");
    serde_json::from_str(&fs::read_to_string(path).expect("read schema")).expect("schema JSON")
}

/// A temporary Glint home plus a workspace for source and exported files.
struct Env {
    tmp: tempfile::TempDir,
}

impl Drop for Env {
    fn drop(&mut self) {
        remove_packages(&self.home().join("data"));
    }
}

impl Env {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("home")).unwrap();
        fs::create_dir(tmp.path().join("work")).unwrap();
        Self { tmp }
    }

    fn home(&self) -> PathBuf {
        self.tmp.path().join("home")
    }

    fn work(&self) -> PathBuf {
        self.tmp.path().join("work")
    }

    /// Run `glint ARGS --json` in the workspace with `GLINT_HOME` set, check
    /// the exit code, the empty stderr and the envelope schema; when `shape`
    /// is given, also validate `data` against `#/$defs/data/<shape>`.
    fn json(&self, args: &[&str], expected_exit: i32, shape: Option<&str>) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(args)
            .arg("--json")
            .env("GLINT_HOME", self.home())
            .current_dir(self.work())
            .output()
            .expect("run glint");
        let stdout = String::from_utf8(output.stdout).expect("UTF-8 stdout");
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "glint {args:?}\n{stdout}"
        );
        assert!(output.stderr.is_empty(), "--json keeps stderr empty");
        let envelope: Value = serde_json::from_str(&stdout).expect("one JSON document");
        let root = output_schema();
        let errors = schema::validate(&root, &envelope);
        assert!(errors.is_empty(), "glint {args:?}: {errors:#?}\n{stdout}");
        if let Some(shape) = shape {
            let reference = format!("#/$defs/data/{shape}");
            let errors = schema::validate_at(&root, &reference, &envelope["data"]);
            assert!(
                errors.is_empty(),
                "glint {args:?} {shape}: {errors:#?}\n{stdout}"
            );
        }
        envelope
    }

    /// Human mode: exit code and stdout.
    fn plain(&self, args: &[&str]) -> (i32, String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(args)
            .env("GLINT_HOME", self.home())
            .current_dir(self.work())
            .output()
            .expect("run glint");
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn active_digest(&self) -> Value {
        self.json(&["theme", "list"], OK, Some("themeList"))["data"]["active"]["digest"].clone()
    }

    /// Write a synthetic theme directory in the workspace and pack it into a
    /// `.glint` with the deterministic `glint-package` writer.
    fn theme_archive(&self, id: &str, version: &str) -> PathBuf {
        let dir = self.work().join(format!("{id}-{version}-src"));
        write_theme(&dir, id, version, "optionalCapabilities");
        let archive = self.work().join(format!("{id}-{version}.glint"));
        glint_package::pack_directory(&dir, &archive).unwrap();
        archive
    }
}

fn write_theme(dir: &Path, id: &str, version: &str, panel_role: &str) {
    let manifest = format!(
        r#"{{
  "schemaVersion": 1,
  "kind": "theme",
  "id": "{id}",
  "name": "Fixture {id}",
  "version": "{version}",
  "author": {{ "name": "Fixture Author" }},
  "license": "MIT",
  "compatibility": {{ "glint": ">=0.1.0", "platforms": ["windows", "linux", "macos"] }},
  "renderer": {{ "kind": "glint-web", "entrypointVersion": 1 }},
  "{panel_role}": ["surface.panel"],
  "tokens": "theme/tokens.json",
  "surfaces": {{ "panel": {{ "entry": "dist/panel/index.html" }} }}
}}"#
    );
    for (name, content) in [
        ("glint.json", manifest.as_str()),
        ("theme/tokens.json", TOKENS),
        (
            "dist/panel/index.html",
            "<!doctype html><html><head></head><body>panel</body></html>",
        ),
    ] {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

#[test]
fn import_list_export_reimport_preserves_manifest_and_hash() {
    let env = Env::new();
    let archive = env.theme_archive("dev.example.midnight", "1.2.0");
    let source_bytes = fs::read(&archive).unwrap();

    // An empty store lists nothing and has no active theme.
    let list = env.json(&["theme", "list"], OK, Some("themeList"));
    assert_eq!(list["data"]["packages"], Value::Array(Vec::new()));
    assert_eq!(list["data"]["active"], Value::Null);

    let imported = env.json(
        &["theme", "import", archive.to_str().unwrap()],
        OK,
        Some("themeImport"),
    );
    let package = &imported["data"]["package"];
    assert_eq!(package["id"], "dev.example.midnight");
    assert_eq!(package["version"], "1.2.0");
    assert_eq!(package["origin"], "local");
    assert_eq!(package["active"], false, "import never activates");
    assert_eq!(imported["data"]["alreadyInstalled"], false);
    let digest = package["digest"].as_str().unwrap().to_owned();

    let list = env.json(&["theme", "list"], OK, Some("themeList"));
    assert_eq!(list["data"]["packages"].as_array().unwrap().len(), 1);
    assert_eq!(list["data"]["packages"][0]["digest"], digest.as_str());

    // Export to the default name in the working directory, and with -o.
    let exported = env.json(
        &["theme", "export", "dev.example.midnight"],
        OK,
        Some("themeExport"),
    );
    assert_eq!(exported["data"]["canonical"], true);
    assert_eq!(exported["data"]["archive"]["sha256"], digest.as_str());
    let default_out = env.work().join("dev.example.midnight-1.2.0.glint");
    assert_eq!(fs::read(&default_out).unwrap(), source_bytes);

    let out = env.work().join("out.glint");
    let exported = env.json(
        &[
            "theme",
            "export",
            "-o",
            out.to_str().unwrap(),
            "dev.example.midnight@1.2.0",
        ],
        OK,
        Some("themeExport"),
    );
    assert_eq!(exported["data"]["package"]["digest"], digest.as_str());
    assert_eq!(fs::read(&out).unwrap(), source_bytes);
    // No local path of the home or workspace inside the archive.
    let bytes = fs::read(&out).unwrap();
    for needle in [
        env.tmp.path().to_string_lossy().into_owned(),
        "install.record".into(),
    ] {
        assert!(
            !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
            "{needle} leaked into the export"
        );
    }

    // Re-import is idempotent: same digest, nothing added.
    let again = env.json(
        &["theme", "import", out.to_str().unwrap()],
        OK,
        Some("themeImport"),
    );
    assert_eq!(again["data"]["alreadyInstalled"], true);
    assert_eq!(again["data"]["package"]["digest"], digest.as_str());
    let list = env.json(&["theme", "list"], OK, Some("themeList"));
    assert_eq!(list["data"]["packages"].as_array().unwrap().len(), 1);

    // Re-import into another home: the same manifest and hash.
    let other = Env::new();
    let reimported = other.json(
        &["theme", "import", out.to_str().unwrap()],
        OK,
        Some("themeImport"),
    );
    assert_eq!(reimported["data"]["package"]["digest"], digest.as_str());
    assert_eq!(reimported["data"]["package"]["id"], "dev.example.midnight");
    assert_eq!(reimported["data"]["package"]["version"], "1.2.0");

    // Use, then remove is refused while active, allowed afterwards.
    let used = env.json(
        &["theme", "use", "dev.example.midnight"],
        OK,
        Some("themeActivation"),
    );
    assert_eq!(used["data"]["active"]["profile"], "default");
    assert_eq!(used["data"]["active"]["digest"], digest.as_str());
    assert_eq!(used["data"]["previous"], Value::Null);
    assert_eq!(used["data"]["safeMode"], false);

    let refused = env.json(
        &["theme", "remove", "dev.example.midnight"],
        DEPENDENCY_CONFLICT,
        None,
    );
    assert_eq!(refused["error"]["kind"], "dependency-conflict");
    assert_eq!(refused["error"]["code"], "GLINT_INSTALL_IN_USE");
    assert_eq!(refused["error"]["details"]["profiles"][0], "default");
    env.json(&["theme", "use", "default"], OK, Some("themeActivation"));
    let removed = env.json(
        &["theme", "remove", &format!("sha256:{digest}")],
        OK,
        Some("themeRemove"),
    );
    assert_eq!(removed["data"]["removed"]["id"], "dev.example.midnight");
    let missing = env.json(
        &["theme", "export", "dev.example.midnight"],
        NOT_FOUND,
        None,
    );
    assert_eq!(missing["error"]["kind"], "not-found");
    assert_eq!(missing["error"]["code"], "GLINT_INSTALL_NOT_INSTALLED");
}

#[test]
fn invalid_archive_leaves_the_active_package_unchanged() {
    let env = Env::new();
    let archive = env.theme_archive("dev.example.keep", "1.0.0");
    env.json(&["theme", "import", archive.to_str().unwrap()], OK, None);
    env.json(&["theme", "use", "dev.example.keep"], OK, None);
    let before_active = env.active_digest();
    let before = env.json(&["theme", "list"], OK, Some("themeList"))["data"].clone();

    let broken = env.work().join("broken.glint");
    fs::write(&broken, b"definitely not a zip archive").unwrap();
    let error = env.json(
        &["theme", "import", broken.to_str().unwrap()],
        INVALID_PACKAGE,
        None,
    );
    assert_eq!(error["error"]["code"], "GLINT_PACKAGE_NOT_ZIP");

    // A truncated copy of a real package is refused too.
    let truncated = env.work().join("truncated.glint");
    let bytes = fs::read(&archive).unwrap();
    fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    env.json(
        &["theme", "import", truncated.to_str().unwrap()],
        INVALID_PACKAGE,
        None,
    );

    // A package that tries to take the bundled default theme's ID.
    let impostor = env.theme_archive("official.default", "9.9.9");
    let error = env.json(
        &["theme", "import", impostor.to_str().unwrap()],
        DEPENDENCY_CONFLICT,
        None,
    );
    assert_eq!(error["error"]["code"], "GLINT_INSTALL_RESERVED_ID");

    let missing = env.work().join("missing.glint");
    env.json(
        &["theme", "import", missing.to_str().unwrap()],
        NOT_FOUND,
        None,
    );

    assert_eq!(env.active_digest(), before_active);
    let after = env.json(&["theme", "list"], OK, Some("themeList"))["data"].clone();
    assert_eq!(after, before, "inventory and active theme unchanged");
    let staging = env.home().join("data").join("staging");
    assert_eq!(fs::read_dir(staging).unwrap().count(), 0, "staging cleaned");
}

#[test]
fn safe_mode_always_selects_the_bundled_default_theme() {
    // Empty store.
    let env = Env::new();
    let safe = env.json(&["safe-mode"], OK, Some("themeActivation"));
    assert_eq!(safe["data"]["package"]["id"], "official.default");
    assert_eq!(safe["data"]["package"]["bundled"], true);
    assert_eq!(safe["data"]["active"]["profile"], "safe-mode");
    assert_eq!(safe["data"]["safeMode"], true);
    let bundled = safe["data"]["package"]["digest"]
        .as_str()
        .unwrap()
        .to_owned();

    // After a user theme, safe mode switches back without touching the
    // user's profile; `theme use` then targets the default profile again.
    let archive = env.theme_archive("dev.example.user", "1.0.0");
    env.json(&["theme", "import", archive.to_str().unwrap()], OK, None);
    let used = env.json(&["theme", "use", "dev.example.user"], OK, None);
    assert_eq!(used["data"]["active"]["profile"], "default");
    let user_digest = used["data"]["active"]["digest"].clone();
    let safe = env.json(&["safe-mode"], OK, Some("themeActivation"));
    assert_eq!(safe["data"]["active"]["digest"], bundled.as_str());
    assert_eq!(safe["data"]["previous"]["digest"], user_digest);

    // Damaged store entry (the package tree is gone): the bundled theme is
    // repaired from the binary.
    let entry = env.home().join("data").join("store").join(&bundled);
    let archive = fs::read(entry.join("source.glint")).unwrap();
    glint_package::remove_package_dir(&entry).unwrap();
    fs::create_dir(&entry).unwrap();
    fs::write(entry.join("source.glint"), archive).unwrap();
    let safe = env.json(&["safe-mode"], OK, Some("themeActivation"));
    assert_eq!(safe["data"]["active"]["digest"], bundled.as_str());
    assert!(entry.join("root").join("glint.json").is_file());

    // Corrupt database: quarantined and recreated on open; safe mode works.
    let db = env.home().join("data").join("glint.sqlite3");
    fs::write(
        &db,
        b"this is not a sqlite database at all, just junk bytes",
    )
    .unwrap();
    let safe = env.json(&["safe-mode"], OK, Some("themeActivation"));
    assert_eq!(safe["data"]["active"]["digest"], bundled.as_str());
    assert!(safe["data"]["databaseReplaced"]["keptAs"].is_string());

    // Exporting the default theme and re-importing it is a no-op.
    let out = env.work().join("default.glint");
    let exported = env.json(
        &["theme", "export", "-o", out.to_str().unwrap(), "default"],
        OK,
        Some("themeExport"),
    );
    assert_eq!(exported["data"]["canonical"], true);
    let again = env.json(
        &["theme", "import", out.to_str().unwrap()],
        OK,
        Some("themeImport"),
    );
    assert_eq!(again["data"]["alreadyInstalled"], true);
    assert_eq!(again["data"]["package"]["bundled"], true);
}

/// A database that a newer Glint wrote, or that cannot be migrated, stops
/// every other command, but not safe mode: it keeps that database aside and
/// says where.
#[test]
fn safe_mode_works_when_the_database_cannot_be_used() {
    for (version, code) in [
        (99, "GLINT_STORAGE_SCHEMA_TOO_NEW"),
        // The next migration finds its tables already there.
        (5, "GLINT_STORAGE_MIGRATION_FAILED"),
    ] {
        let env = Env::new();
        let archive = env.theme_archive("dev.example.user", "1.0.0");
        env.json(&["theme", "import", archive.to_str().unwrap()], OK, None);
        let used = env.json(&["theme", "use", "dev.example.user"], OK, None);
        let db = env.home().join("data").join("glint.sqlite3");
        let set_version = |version: i64| {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(&format!("PRAGMA user_version = {version};"))
                .unwrap();
        };
        // An apply that never finished, which leaves with the old database.
        Connection::open(&db)
            .unwrap()
            .execute_batch(
                "INSERT INTO apply_journal
                   SELECT 1, NULL, NULL, NULL, 'default', digest, 0 FROM packages LIMIT 1;
                 INSERT INTO apply_native VALUES
                   (1, 'test', 'accent', 'blue', 'red', 1, 1, 'applied');",
            )
            .unwrap();
        set_version(version);

        let refused = env.json(&["theme", "list"], FAILURE, None);
        assert_eq!(refused["error"]["code"], code);

        let safe = env.json(&["safe-mode"], OK, Some("themeActivation"));
        assert_eq!(safe["data"]["package"]["id"], "official.default");
        assert_eq!(safe["data"]["active"]["profile"], "safe-mode");
        assert_eq!(
            safe["data"]["previous"]["digest"],
            used["data"]["active"]["digest"]
        );
        let replaced = &safe["data"]["databaseReplaced"];
        assert!(replaced["reason"].as_str().unwrap().starts_with(code));
        assert_eq!(replaced["interruptedChange"], json!(["test/accent"]));
        assert!(replaced.get("keptEntries").is_none());
        let kept = Connection::open(replaced["keptAs"].as_str().unwrap()).unwrap();
        let kept: i64 = kept
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, version, "kept as it was");

        // Everything works again, and the installed themes are still there.
        let list = env.json(&["theme", "list"], OK, Some("themeList"));
        assert_eq!(list["data"]["packages"].as_array().unwrap().len(), 2);
        env.json(&["theme", "use", "dev.example.user"], OK, None);
        let safe = env.json(&["safe-mode"], OK, Some("themeActivation"));
        assert!(safe["data"].get("databaseReplaced").is_none());

        set_version(version);
        let (exit, text, _) = env.plain(&["safe-mode"]);
        assert_eq!(exit, OK);
        assert!(text.contains("It was kept as "), "{text}");
        assert!(!text.contains("was interrupted"), "{text}");
    }
}

/// An archive that another ZIP tool wrote comes back out byte for byte, so
/// importing the export again finds the same release.
#[test]
fn a_foreign_archive_survives_export_and_reimport() {
    let env = Env::new();
    let foreign = env.work().join("foreign.glint");
    let entries: Vec<RawEntry> = good_entries()
        .into_iter()
        .filter(|entry| !entry.name.ends_with(b"/"))
        .map(|entry| entry.unix_mode(0o100_600))
        .collect();
    fs::write(&foreign, build_zip(&entries)).unwrap();
    let imported = env.json(
        &["theme", "import", foreign.to_str().unwrap()],
        OK,
        Some("themeImport"),
    );
    let package = &imported["data"]["package"];
    let id = package["id"].as_str().unwrap();

    let out = env.work().join("out.glint");
    let exported = env.json(
        &["theme", "export", "-o", out.to_str().unwrap(), id],
        OK,
        Some("themeExport"),
    );
    assert_eq!(exported["data"]["archive"]["sha256"], package["digest"]);
    assert_eq!(fs::read(&out).unwrap(), fs::read(&foreign).unwrap());

    // Not what Glint's own packer makes of the same files.
    let unpacked = env.work().join("unpacked");
    for entry in entries {
        let path = unpacked.join(String::from_utf8(entry.name).unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, entry.data).unwrap();
    }
    let canonical = env.work().join("canonical.glint");
    glint_package::pack_directory(&unpacked, &canonical).unwrap();
    assert_ne!(fs::read(&canonical).unwrap(), fs::read(&foreign).unwrap());

    let again = env.json(
        &["theme", "import", out.to_str().unwrap()],
        OK,
        Some("themeImport"),
    );
    assert_eq!(again["data"]["alreadyInstalled"], true);
    assert_eq!(again["data"]["package"]["digest"], package["digest"]);
}

#[test]
fn theme_use_default_works_on_an_empty_store() {
    let env = Env::new();
    let used = env.json(&["theme", "use", "default"], OK, Some("themeActivation"));
    assert_eq!(used["data"]["package"]["id"], "official.default");
    assert_eq!(used["data"]["active"]["profile"], "default");
    assert_eq!(used["data"]["safeMode"], false);
}

#[test]
fn lookups_report_ambiguity_and_absence() {
    let env = Env::new();
    for version in ["1.0.0", "2.0.0"] {
        let archive = env.theme_archive("dev.example.multi", version);
        env.json(&["theme", "import", archive.to_str().unwrap()], OK, None);
    }
    let error = env.json(&["theme", "use", "dev.example.multi"], USAGE, None);
    assert_eq!(error["error"]["code"], "GLINT_INSTALL_AMBIGUOUS");
    assert_eq!(
        error["error"]["details"]["candidates"],
        serde_json::json!(["dev.example.multi@1.0.0", "dev.example.multi@2.0.0"])
    );
    env.json(&["theme", "use", "dev.example.multi@2.0.0"], OK, None);
    let error = env.json(&["theme", "remove", "dev.example.none"], NOT_FOUND, None);
    assert_eq!(error["error"]["kind"], "not-found");
    let error = env.json(
        &[
            "theme",
            "export",
            "-o",
            env.work().to_str().unwrap(),
            "dev.example.multi@1.0.0",
        ],
        USAGE,
        None,
    );
    assert_eq!(
        error["error"]["code"],
        "GLINT_INSTALL_EXPORT_DESTINATION_INVALID"
    );
}

#[test]
fn human_output_and_errors() {
    let env = Env::new();
    let (code, stdout, _) = env.plain(&["theme", "list"]);
    assert_eq!(code, OK);
    assert!(stdout.contains("No themes installed"), "{stdout}");
    let (code, stdout, _) = env.plain(&["safe-mode"]);
    assert_eq!(code, OK);
    assert!(
        stdout.starts_with("safe mode: official.default"),
        "{stdout}"
    );
    let (code, stdout, stderr) = env.plain(&["theme", "remove", "dev.example.none"]);
    assert_eq!(code, NOT_FOUND);
    assert!(stdout.is_empty());
    assert!(stderr.starts_with("error[not-found]:"), "{stderr}");
    assert!(stderr.contains("\n  hint: Check the spelling"), "{stderr}");
}

#[test]
fn capability_preflight_preserves_active_and_reports_optional_degradation() {
    let env = Env::new();
    let initial = env.json(&["safe-mode"], OK, Some("themeActivation"));
    let dir = env.work().join("required-panel");
    write_theme(
        &dir,
        "dev.example.required",
        "1.0.0",
        "requiredCapabilities",
    );
    let import_args = ["theme", "import", dir.to_str().unwrap()];
    let (exit, text, _) = env.plain(&import_args);
    assert_eq!(exit, 0, "{text}");
    assert!(
        text.contains("surface.panel (required): blocking (unknown-capability)"),
        "{text}"
    );
    let imported = env.json(&import_args, OK, Some("themeImport"));
    assert!(imported["data"].get("capabilityNotices").is_none());
    assert_eq!(imported["data"]["active"], initial["data"]["active"]);
    let denied = env.json(
        &["theme", "use", "dev.example.required"],
        MISSING_CAPABILITY,
        None,
    );
    assert_eq!(denied["error"]["code"], "GLINT_DAEMON_THEME_INCOMPATIBLE");
    let refusal = &denied["error"]["details"]["refusal"];
    assert_eq!(refusal["code"], "theme-incompatible");
    assert_eq!(
        refusal,
        &serde_json::json!({"code":"theme-incompatible","notices":[{
            "id":"surface.panel","role":"required","status":"blocking","reason":"unknown-capability"
        }]})
    );
    assert_eq!(
        env.json(&["theme", "list"], OK, Some("themeList"))["data"]["active"],
        initial["data"]["active"]
    );

    let used = env.json(&["theme", "use", "default"], OK, Some("themeActivation"));
    assert!(used["data"].get("capabilityNotices").is_none());
    let (exit, text, _) = env.plain(&["theme", "use", "default"]);
    assert_eq!(exit, 0, "{text}");
    assert!(
        text.contains("surface.panel (optional): disabled (unknown-capability)"),
        "{text}"
    );
}

/// A theme in use is refused with the profiles that use it; `--fallback` is
/// the explicit way to remove it and gives them the default theme (INS-009).
#[test]
fn a_used_theme_is_removed_only_with_a_fallback() {
    let env = Env::new();
    let archive = env.theme_archive("dev.example.user", "1.0.0");
    env.json(&["theme", "import", archive.to_str().unwrap()], OK, None);
    env.json(&["theme", "use", "dev.example.user"], OK, None);
    let refused = env.json(
        &["theme", "remove", "dev.example.user"],
        DEPENDENCY_CONFLICT,
        None,
    );
    assert_eq!(refused["error"]["details"]["profiles"], json!(["default"]));

    let removed = env.json(
        &["theme", "remove", "--fallback", "dev.example.user"],
        OK,
        Some("themeRemove"),
    );
    assert_eq!(removed["data"]["movedProfiles"], json!(["default"]));
    let list = env.json(&["theme", "list"], OK, Some("themeList"));
    let packages = list["data"]["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0]["id"], "official.default");
    assert_eq!(list["data"]["active"]["profile"], "default");
    assert_eq!(list["data"]["active"]["digest"], packages[0]["digest"]);
}
