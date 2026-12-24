//! `glint doctor` and `glint status` (CLI-003): read-only diagnostics,
//! redacted by default, against a temporary `GLINT_HOME` whose path holds a
//! synthetic user name, with and without a real `glint-daemon`.
//!
//! Default output (JSON, text and the support bundle) must contain neither
//! the user name, the home or Glint paths, the computer name, nor any
//! environment value such as a token; `--include-sensitive` needs `--yes`
//! (or a terminal answer) and then shows them. Every `--json` document is
//! validated against the envelope and `$defs/data/doctor` or
//! `$defs/data/status`. Run with `cargo test -p glint-cli --test doctor`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use support::daemon::Daemon;
use support::remove_packages::remove_packages;
use support::schema;

const OK: i32 = 0;
const USAGE: i32 = 2;

/// A synthetic user name; it appears in every path of the fixture.
const USER: &str = "glintfixtureuser";
/// A synthetic computer name.
const HOST: &str = "GLINT-FIXTURE-HOST";
/// A token-like environment value that must never be printed.
const TOKEN: &str = "ghp_fixtureTOKENvalue0123456789";

fn output_schema() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/glint-cli-output-v1.schema.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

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
        fs::create_dir_all(tmp.path().join(USER).join("glint")).unwrap();
        fs::create_dir_all(tmp.path().join(USER).join("work")).unwrap();
        Self { tmp }
    }

    fn user_home(&self) -> PathBuf {
        self.tmp.path().join(USER)
    }

    fn home(&self) -> PathBuf {
        self.user_home().join("glint")
    }

    fn work(&self) -> PathBuf {
        self.user_home().join("work")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run glint")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_glint"));
        command
            .args(args)
            .env("GLINT_HOME", self.home())
            .env("USERNAME", USER)
            .env("USER", USER)
            .env("USERPROFILE", self.user_home())
            .env("HOME", self.user_home())
            .env("COMPUTERNAME", HOST)
            .env("HOSTNAME", HOST)
            .env("GITHUB_TOKEN", TOKEN)
            .env("GLINT_FIXTURE_SSID", "FixtureHomeWifi")
            .current_dir(self.work());
        command
    }

    fn json(&self, args: &[&str], expected_exit: i32, shape: Option<&str>) -> (Value, String) {
        let mut all = args.to_vec();
        all.push("--json");
        let output = self.run(&all);
        let stdout = String::from_utf8(output.stdout).unwrap();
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
            let errors =
                schema::validate_at(&root, &format!("#/$defs/data/{shape}"), &envelope["data"]);
            assert!(
                errors.is_empty(),
                "glint {args:?} {shape}: {errors:#?}\n{stdout}"
            );
        }
        (envelope, stdout)
    }
}

#[test]
fn doctor_reports_only_the_active_profiles_lock_count() {
    let env = Env::new();
    let (_, empty_report) = env.json(&["doctor"], OK, Some("doctor"));
    assert!(empty_report.contains("active profile install locks: unavailable"));
    let paths = glint_storage::GlintPaths::under_root(env.home()).unwrap();
    drop(glint_storage::Storage::open(&paths).unwrap());
    let connection = glint_storage::rusqlite::Connection::open(paths.database_file()).unwrap();
    connection
        .execute_batch(
            "INSERT INTO profiles VALUES
                ('fixture-active-profile', 'Private A', 'base-a', 0, 0),
                ('fixture-other-profile', 'Private B', 'base-b', 0, 0);
             INSERT INTO install_locks VALUES
                ('fixture-active-profile', 'fixture-private-digest-a'),
                ('fixture-other-profile', 'fixture-private-digest-b'),
                ('fixture-other-profile', 'fixture-private-digest-c');",
        )
        .unwrap();

    let report = || {
        let (envelope, stdout) = env.json(&["doctor"], OK, Some("doctor"));
        let data = &envelope["data"];
        assert_eq!(data["storage"]["pins"], 3, "v1 aggregate stays intact");
        let message = data["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == "database")
            .expect("database diagnostic")["message"]
            .as_str()
            .unwrap()
            .to_owned();
        for private in ["fixture-active-profile", "fixture-other-profile"] {
            assert!(
                !message.contains(private),
                "lock diagnostic leaked {private}"
            );
        }
        assert!(!stdout.contains("fixture-private-digest"));
        message
    };

    assert!(report().contains("active profile install locks: no active profile"));
    connection
        .execute(
            "INSERT INTO active_profile VALUES (1, 'fixture-active-profile', 0)",
            [],
        )
        .unwrap();
    assert!(report().contains("active profile install locks: 1"));

    connection
        .execute(
            "UPDATE install_locks SET profile_id = 'fixture-other-profile'
             WHERE profile_id = 'fixture-active-profile'",
            [],
        )
        .unwrap();
    assert!(report().contains("active profile install locks: 0"));
}

/// Fail if `text` contains any sensitive value, in any spelling a JSON
/// encoder or a path API could produce.
fn assert_redacted(env: &Env, text: &str) {
    let lower = text.to_lowercase();
    for needle in [USER, HOST, TOKEN, "FixtureHomeWifi"] {
        assert!(
            !lower.contains(&needle.to_lowercase()),
            "{needle} leaked:\n{text}"
        );
    }
    let tmp = env.tmp.path().to_string_lossy().to_lowercase();
    for spelling in [
        tmp.clone(),
        tmp.replace('\\', "/"),
        tmp.replace('\\', "\\\\"),
    ] {
        assert!(!lower.contains(&spelling), "temp path leaked:\n{text}");
    }
}

#[test]
fn offline_doctor_and_status_are_redacted_and_valid() {
    let env = Env::new();
    let (doctor, stdout) = env.json(&["doctor"], OK, Some("doctor"));
    assert_redacted(&env, &stdout);
    let data = &doctor["data"];
    assert_eq!(data["redacted"], true);
    assert_eq!(data["core"]["state"], "not-running");
    assert_eq!(data["paths"]["data"]["path"], "<glint-data>");
    assert_eq!(data["paths"]["source"], "glint-home");
    assert_eq!(data["storage"]["database"]["present"], false);
    assert!(
        data["privacy"]["notCollected"]
            .as_array()
            .unwrap()
            .contains(&Value::from("wifi-ssids"))
    );
    // Diagnostics never create or change state.
    assert!(
        !env.home().join("data").exists()
            || fs::read_dir(env.home().join("data"))
                .unwrap()
                .next()
                .is_none()
    );

    let (status, stdout) = env.json(&["status"], OK, Some("status"));
    assert_redacted(&env, &stdout);
    assert_eq!(status["data"]["core"]["state"], "not-running");
    assert_eq!(status["data"]["theme"]["active"], Value::Null);
    assert_eq!(status["data"]["dataDir"], Value::Null);

    // Human output is redacted too.
    for args in [&["doctor"][..], &["status"][..]] {
        let output = env.run(args);
        assert_eq!(output.status.code(), Some(OK));
        assert_redacted(&env, &String::from_utf8(output.stdout).unwrap());
        assert_redacted(&env, &String::from_utf8(output.stderr).unwrap());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn doctor_does_not_export_an_unrecognized_desktop_hint() {
    let env = Env::new();
    let hint = "FixtureOpaqueDesktop42";
    let display = "FixtureOpaqueDisplay84";
    let output = env
        .command(&["doctor", "--json", "-o", "session-bundle.json"])
        .env("XDG_CURRENT_DESKTOP", hint)
        .env("XDG_SESSION_TYPE", "wayland")
        .env("WAYLAND_DISPLAY", display)
        .env("XDG_RUNTIME_DIR", env.work())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(OK));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let bundle = fs::read_to_string(env.work().join("session-bundle.json")).unwrap();
    let envelope: Value = serde_json::from_str(&stdout).unwrap();
    let bundle_json: Value = serde_json::from_str(&bundle).unwrap();
    let schema = output_schema();
    assert!(schema::validate(&schema, &envelope).is_empty());
    assert!(schema::validate_at(&schema, "#/$defs/data/doctor", &bundle_json["report"]).is_empty());
    for report in [&envelope["data"], &bundle_json["report"]] {
        assert_eq!(report["system"]["compositor"], Value::Null);
        assert_eq!(report["system"]["wayland"], "detected");
        // Nothing listens there; the name of the socket is not repeated.
        assert_eq!(report["protocols"]["wayland"], "failed");
        assert_eq!(report["protocols"]["waylandError"], "temporary-unavailable");
        assert_eq!(
            report["protocols"]["waylandProtocols"],
            serde_json::json!([])
        );
    }
    for output in [&stdout, &bundle] {
        assert!(!output.contains(hint));
        assert!(!output.contains(display));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn doctor_reduces_recognized_and_conflicting_desktop_hints_to_safe_values() {
    let env = Env::new();
    for (hint, expected) in [
        ("fixture-vendor:GNOME:gnome", Value::from("gnome")),
        ("Sway:Niri", Value::Null),
    ] {
        let output = env
            .command(&["doctor", "--json"])
            .env("XDG_CURRENT_DESKTOP", hint)
            .env("USER", "gnome")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(OK));
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let envelope: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(envelope["data"]["system"]["compositor"], expected);
        assert!(!stdout.contains("fixture-vendor"));
    }
}

#[test]
fn sensitive_output_needs_confirmation() {
    let env = Env::new();
    // Installed state, so the database and the active record exist.
    let (_, _) = env.json(&["safe-mode"], OK, Some("themeActivation"));

    let (refused, _) = env.json(&["doctor", "--include-sensitive"], USAGE, None);
    assert_eq!(refused["error"]["code"], "GLINT_CLI_CONFIRMATION_REQUIRED");
    let (refused, _) = env.json(&["status", "--yes"], USAGE, None);
    assert_eq!(refused["error"]["code"], "GLINT_CLI_USAGE");

    let (doctor, _) = env.json(
        &["doctor", "--include-sensitive", "--yes"],
        OK,
        Some("doctor"),
    );
    let data = &doctor["data"];
    assert_eq!(data["redacted"], false);
    let shown = data["paths"]["data"]["path"].as_str().unwrap();
    assert!(shown.contains(USER), "{shown}");
    assert_eq!(data["storage"]["database"]["present"], true);
    assert_eq!(data["storage"]["database"]["quickCheck"], "ok");
    assert_eq!(data["storage"]["packages"], 1);
    assert_eq!(data["theme"]["active"]["profile"], "safe-mode");
    // Never collected, even when sensitive output is confirmed.
    let text = doctor.to_string();
    assert!(!text.contains(TOKEN));
    assert!(!text.contains("FixtureHomeWifi"));

    let (status, _) = env.json(
        &["status", "--include-sensitive", "--yes"],
        OK,
        Some("status"),
    );
    assert!(status["data"]["dataDir"].as_str().unwrap().contains(USER));
    assert_eq!(status["data"]["packages"]["installed"], 1);
}

#[test]
fn the_support_bundle_is_redacted() {
    let env = Env::new();
    let (doctor, stdout) = env.json(&["doctor", "-o", "bundle.json"], OK, Some("doctor"));
    assert_redacted(&env, &stdout);
    assert_eq!(doctor["data"]["bundle"]["path"], "bundle.json");
    let bundle_text = fs::read_to_string(env.work().join("bundle.json")).unwrap();
    assert_redacted(&env, &bundle_text);
    let bundle: Value = serde_json::from_str(&bundle_text).unwrap();
    assert_eq!(bundle["kind"], "glint-support-bundle");
    let errors = schema::validate_at(&output_schema(), "#/$defs/data/doctor", &bundle["report"]);
    assert!(errors.is_empty(), "{errors:#?}");
    assert_eq!(bundle["report"]["redacted"], true);
}

#[test]
fn doctor_and_bundle_keep_placeholder_when_user_name_collides() {
    let env = Env::new();
    let output = env
        .command(&["doctor", "-o", "bundle.json", "--json"])
        .env_clear()
        .env("GLINT_HOME", env.home())
        .env("HOME", env.user_home())
        .env("USER", "cache")
        .env("HOSTNAME", HOST)
        .output()
        .expect("run glint");
    assert_eq!(output.status.code(), Some(OK));
    assert!(output.stderr.is_empty());

    let stdout = String::from_utf8(output.stdout).unwrap();
    let bundle_text = fs::read_to_string(env.work().join("bundle.json")).unwrap();
    assert_redacted(&env, &stdout);
    assert_redacted(&env, &bundle_text);
    let doctor: Value = serde_json::from_str(&stdout).unwrap();
    let bundle: Value = serde_json::from_str(&bundle_text).unwrap();
    for report in [&doctor["data"], &bundle["report"]] {
        let errors = schema::validate_at(&output_schema(), "#/$defs/data/doctor", report);
        assert!(errors.is_empty(), "{errors:#?}");
    }
    assert_eq!(
        [
            doctor["data"]["paths"]["cache"]["path"].as_str(),
            bundle["report"]["paths"]["cache"]["path"].as_str(),
        ],
        [Some("<glint-cache>"); 2]
    );
}

#[test]
fn confirmed_stdout_does_not_change_the_exported_report() {
    let env = Env::new();
    let path = env.work().join("bundle.json");
    let (doctor, _) = env.json(
        &[
            "doctor",
            "-o",
            path.to_str().unwrap(),
            "--include-sensitive",
            "--yes",
        ],
        OK,
        Some("doctor"),
    );
    assert_eq!(doctor["data"]["privacy"]["redacted"], false);
    assert_eq!(doctor["data"]["bundle"]["path"], path.to_str().unwrap());
    let bytes = fs::read_to_string(path).unwrap();
    assert_redacted(&env, &bytes);
    let bundle: Value = serde_json::from_str(&bytes).unwrap();
    let report = &bundle["report"];
    assert!(schema::validate_at(&output_schema(), "#/$defs/data/doctor", report).is_empty());
    assert_eq!(report["redacted"], true);
    assert_eq!(report["privacy"]["redacted"], true);
    assert_eq!(report["paths"]["data"]["path"], "<glint-data>");
}

#[test]
fn the_shared_report_never_records_its_export_destination() {
    let env = Env::new();
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("fictional-transfer-destination.json");
    for sensitive in [false, true] {
        let mut args = vec!["doctor", "-o", path.to_str().unwrap()];
        if sensitive {
            args.extend(["--include-sensitive", "--yes"]);
        }
        let (result, _) = env.json(&args, OK, Some("doctor"));
        assert!(
            result["data"]["bundle"]["path"]
                .as_str()
                .unwrap()
                .contains("fictional-transfer-destination.json")
        );
        let bytes = fs::read_to_string(&path).unwrap();
        assert!(!bytes.contains("fictional-transfer-destination"));
        let bundle: Value = serde_json::from_str(&bytes).unwrap();
        assert!(bundle["report"]["bundle"].is_null());
        assert!(
            schema::validate_at(&output_schema(), "#/$defs/data/doctor", &bundle["report"])
                .is_empty()
        );
    }
}

#[test]
fn machine_fields_survive_collisions_with_synthetic_names() {
    let env = Env::new();
    let result = env
        .command(&["doctor", "--json"])
        .env("USERNAME", "core")
        .env("USER", "running")
        .env("HOSTNAME", "warn")
        .output()
        .unwrap();
    assert!(result.status.success());
    let report = &serde_json::from_slice::<Value>(&result.stdout).unwrap()["data"];
    assert!(schema::validate_at(&output_schema(), "#/$defs/data/doctor", report).is_empty());
    assert_eq!(report["core"]["state"], "not-running");
    assert_eq!(report["overall"], "warn");
    let core = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "core")
        .unwrap();
    assert!(core["message"].as_str().unwrap().contains("<user>"));
}

#[test]
fn unresolved_status_paths_keep_typed_errors_without_the_private_path() {
    let env = Env::new();
    let private = "fixture-relative-location";
    let result = env
        .command(&["status", "--json"])
        .env("GLINT_HOME", private)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let body: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(schema::validate(&output_schema(), &body).is_empty());
    assert_eq!(body["error"]["kind"], "failure");
    assert_eq!(
        body["error"]["code"],
        body["error"]["details"]["storageCode"]
    );
    assert!(
        body["error"]["code"]
            .as_str()
            .unwrap()
            .starts_with("GLINT_STORAGE_")
    );
    assert!(!body.to_string().contains(private));
}

/// INS-010: a data path that SQLite cannot open is reported with its length
/// and the limit, never with the path.
#[test]
fn doctor_reports_a_database_path_that_is_too_long() {
    let env = Env::new();
    let limit = glint_storage::MAX_DATABASE_PATH_BYTES;
    let mut home = env.home();
    while home.as_os_str().len() <= limit {
        home.push("d".repeat(100));
    }
    let length = home.join("data").join("glint.sqlite3").as_os_str().len();
    let output = env
        .command(&["doctor", "--json"])
        .env("GLINT_HOME", &home)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(OK));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_redacted(&env, &stdout);
    let body: Value = serde_json::from_str(&stdout).unwrap();
    assert!(schema::validate(&output_schema(), &body).is_empty());
    let data = &body["data"];
    assert_eq!(data["overall"], "fail");
    let check = data["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "database")
        .unwrap();
    assert_eq!(check["status"], "fail");
    let message = check["message"].as_str().unwrap();
    for part in [
        "GLINT_STORAGE_DATABASE",
        &format!("{length} bytes"),
        &format!("at most {limit}"),
        "GLINT_HOME",
    ] {
        assert!(message.contains(part), "{part} missing: {message}");
    }
    assert!(!home.exists(), "diagnostics never create state");
}

/// INS-010: a healthy database beyond Windows' 260 characters is read like
/// any other one.
#[test]
fn doctor_reads_a_database_at_a_long_path() {
    let env = Env::new();
    let mut home = env.home();
    while home.as_os_str().len() <= 260 {
        home.push("d".repeat(60));
    }
    let paths = glint_storage::GlintPaths::under_root(&home).unwrap();
    drop(glint_storage::Storage::open(&paths).unwrap());
    let output = env
        .command(&["doctor", "--json"])
        .env("GLINT_HOME", &home)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(OK));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_redacted(&env, &stdout);
    let body: Value = serde_json::from_str(&stdout).unwrap();
    let data = &body["data"];
    let database = &data["storage"]["database"];
    assert_eq!(database["readable"], true, "{database}");
    assert_eq!(database["quickCheck"], "ok");
    let check = data["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "database")
        .unwrap();
    assert_eq!(check["status"], "ok", "{check}");
}

/// SQLite gets the canonical path, so its errors can name the place behind a
/// link. That place is replaced like the configured one.
#[cfg(unix)]
#[test]
fn the_place_behind_a_link_is_redacted_too() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("private-share");
    fs::create_dir(&real).unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let paths = glint_storage::GlintPaths::under_root(link.join("glint")).unwrap();
    drop(glint_storage::Storage::open(&paths).unwrap());
    let opened = paths.sqlite_file().unwrap();
    assert!(opened.to_string_lossy().contains("private-share"));
    let redactor = glint_diagnostics::Redactor::for_user(Some(&paths));
    let shown = redactor.text(&format!("unable to open {}", opened.display()));
    assert_eq!(shown, "unable to open <glint-data>/glint.sqlite3");
}

#[test]
fn doctor_and_status_read_a_running_core_over_ipc() {
    let env = Env::new();
    let daemon = Daemon::start(&env.home());
    // A theme imported from a path holding the user name: its locator and
    // the core's warnings must not leak it.
    let (_, _) = env.json(&["safe-mode"], OK, Some("themeActivation"));

    let (status, stdout) = env.json(&["status"], OK, Some("status"));
    assert_redacted(&env, &stdout);
    let core = &status["data"]["core"];
    assert_eq!(core["state"], "running");
    assert_eq!(core["pid"], daemon.pid());
    assert_eq!(core["lifecycle"], "ready");
    assert_eq!(core["apiVersion"], 1);
    assert_eq!(core["connections"]["refusedBusy"], 0);
    assert_eq!(core["connections"]["timedOut"], 0);
    let presented = &status["data"]["theme"]["presented"];
    assert_eq!(presented["themeId"], "official.default");
    assert_eq!(presented["profile"], "safe-mode");
    // The documented resolution fields, per surface (PRF-003). Only
    // Windows has a surface host; every other system says that it cannot show
    // the panel.
    let panel = presented["resolution"]
        .as_array()
        .unwrap()
        .iter()
        .find(|report| report["surface"] == "panel")
        .unwrap();
    assert_eq!(panel["source"], "official.default@0.2.0");
    assert_eq!(panel["override"], Value::Null);
    let host = panel["host"].as_str().unwrap();
    assert!(host.starts_with(std::env::consts::OS), "{host}");
    let capability = if cfg!(windows) {
        "supported"
    } else {
        "unknown-capability"
    };
    assert_eq!(panel["capability"], capability);
    // The default theme asks like any other, and nobody has said yes here.
    let permissions = panel["permissions"].as_array().unwrap();
    assert!(
        permissions
            .iter()
            .all(|permission| permission["granted"] == false)
    );
    assert!(
        permissions
            .iter()
            .any(|permission| permission["id"] == "system.audio.read")
    );
    assert_eq!(panel["fallback"], Value::Null);
    assert_eq!(status["data"]["packages"]["installed"], 1);

    let text = env.run(&["status"]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains(&format!(
            "  panel: source official.default@0.2.0; override none; host {host}; "
        )),
        "{text}"
    );

    let (doctor, stdout) = env.json(&["doctor"], OK, Some("doctor"));
    assert_redacted(&env, &stdout);
    let data = &doctor["data"];
    assert_eq!(
        data["theme"]["presented"]["resolution"],
        presented["resolution"]
    );
    assert_eq!(data["capabilities"]["adapter"], host);
    assert!(
        data["versions"]["core"]
            .as_str()
            .unwrap()
            .starts_with("glint-daemon/")
    );
    assert!(!data["warnings"].as_array().unwrap().is_empty());
    assert_eq!(data["storage"]["database"]["readable"], true);

    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");
}

struct NoControl;

impl glint_ipc::Control for NoControl {
    fn shutdown(&self) -> Result<bool, glint_ipc::IpcError> {
        Ok(false)
    }
}

/// Providers are named, not only counted. The core here is a fixture: the
/// shipped one has no native adapter yet, so it names none.
#[test]
fn doctor_names_every_provider_the_core_reports() {
    use glint_ipc::{CapabilityState, CapabilitySummary, CoreSnapshot, Hub, ServerOptions};

    let env = Env::new();
    let paths = glint_storage::GlintPaths::under_root(env.home()).unwrap();
    paths.ensure_dirs().unwrap();
    let mut capabilities = CapabilitySummary::new("windows", 1, 3, 1, None);
    capabilities.states = [
        ("system.audio.read", "supported"),
        ("system.audio.write", "permission-required"),
        // Neither the name nor the state is one a Glint core has.
        ("system.fixture-secret", "supported"),
        ("surface.panel", "fixture-secret"),
    ]
    .map(|(id, state)| CapabilityState {
        id: id.into(),
        state: state.into(),
    })
    .to_vec();
    let mut snapshot = CoreSnapshot::new(1);
    snapshot.capabilities = Some(capabilities);
    let server = glint_ipc::serve(
        &paths,
        std::sync::Arc::new(Hub::new(snapshot)),
        std::sync::Arc::new(NoControl),
        ServerOptions::default(),
    )
    .unwrap();

    let (doctor, stdout) = env.json(&["doctor"], OK, Some("doctor"));
    assert_eq!(
        doctor["data"]["capabilities"]["providers"],
        serde_json::json!([
            { "id": "system.audio.read", "state": "supported" },
            { "id": "system.audio.write", "state": "permission-required" },
            { "id": "surface.panel", "state": "<redacted>" },
        ])
    );
    assert!(!stdout.contains("fixture-secret"));
    let text = String::from_utf8(env.run(&["doctor"]).stdout).unwrap();
    assert!(
        text.contains(
            "providers: system.audio.read (supported), system.audio.write (permission-required), \
             surface.panel (<redacted>)"
        ),
        "{text}"
    );
    server.stop();
}
