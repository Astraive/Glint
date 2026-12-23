//! `glint recover` (INS-005): a theme change that a crash interrupted is
//! found at the next start, offered for recovery and rolled back, offline and
//! through a running core; what could not be restored is named and is exit 18
//! (`rollback-incomplete`).
//!
//! The crash is injected into the real installer in this process. The native
//! preference belongs to a made-up adapter that is gone afterwards, as no
//! real one exists yet, so nothing on the machine is changed. Run with
//! `cargo test -p glint-cli --test recovery`.

mod support;

use std::path::Path;

use glint_installer::{
    ApplyPlan, FaultPoint, Installer, NativeAdapter, NativeChange, NativeError, RestoreSemantics,
    SurfaceHost,
};
use glint_storage::GlintPaths;
use serde_json::{Value, json};
use support::daemon::Daemon;
use support::home::Home;

const OK: i32 = 0;
const ROLLBACK_INCOMPLETE: i32 = 18;

struct Wallpaper;

impl NativeAdapter for Wallpaper {
    fn id(&self) -> &str {
        "test.wallpaper"
    }
    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::REVERSIBLE
    }
    fn snapshot(&mut self, _setting: &str) -> Result<String, NativeError> {
        Ok("old.png".into())
    }
    fn apply(&mut self, _setting: &str, _value: &str) -> Result<(), NativeError> {
        Ok(())
    }
    fn restore(&mut self, _setting: &str, _snapshot: &str) -> Result<(), NativeError> {
        Ok(())
    }
}

struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

/// A home with the default theme active, and a change to another theme
/// interrupted at `point`.
fn interrupted(point: FaultPoint) -> Home {
    let home = Home::new();
    home.json(&["theme", "use", "default"], OK);
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/package-fixtures/valid-minimal");
    let imported = home.json(&["theme", "import", fixture.to_str().unwrap()], OK);
    let digest = imported["data"]["package"]["digest"].as_str().unwrap();

    let paths = GlintPaths::under_root(home.root()).unwrap();
    let mut installer = Installer::open(&paths).unwrap();
    installer.set_fault_injector(move |at| at == point);
    let plan = ApplyPlan::new("default", digest).with_native(NativeChange::new(
        "test.wallpaper",
        "image",
        "new.png",
    ));
    installer
        .apply(&plan, &mut NoSurfaces, &mut [Box::new(Wallpaper)])
        .unwrap_err();
    home
}

fn active(home: &Home) -> Value {
    home.json(&["theme", "list"], OK)["data"]["active"].clone()
}

fn recovery_check(home: &Home) -> Value {
    let doctor = home.json(&["doctor"], OK);
    doctor["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "recovery")
        .unwrap()
        .clone()
}

#[test]
fn an_interrupted_change_that_reached_no_setting_is_undone() {
    let home = interrupted(FaultPoint::ApplyAfterJournal);
    let before = active(&home);
    let recovered = home.data(&["recover"], "applyRecovery");
    assert_eq!(
        recovered,
        json!({ "recovered": true, "restored": [], "active": before, "route": "offline" })
    );
    // Nothing is left to do.
    let again = home.data(&["recover"], "applyRecovery");
    assert_eq!(again["recovered"], false);
    assert_eq!(recovery_check(&home)["status"], "ok");
}

#[test]
fn what_cannot_be_restored_is_named_and_ends_the_recovery() {
    let home = interrupted(FaultPoint::ApplyAfterNative(0));
    let before = active(&home);
    let check = recovery_check(&home);
    assert_eq!(check["status"], "warn");
    assert!(check["message"].as_str().unwrap().contains("glint recover"));

    let error = home.json(&["recover"], ROLLBACK_INCOMPLETE)["error"].clone();
    assert_incomplete(&error, "offline");
    assert_eq!(active(&home), before, "the previous theme is still active");
    assert_eq!(home.data(&["recover"], "applyRecovery")["recovered"], false);
}

#[test]
fn a_running_core_offers_the_recovery_and_performs_it() {
    let home = interrupted(FaultPoint::ApplyAfterNative(0));
    let before = active(&home);
    let daemon = Daemon::start(&home.root());

    // Offered at startup, with the setting that may have been changed.
    let warnings = home.json(&["doctor"], OK)["data"]["warnings"].clone();
    let offer = warnings
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["code"] == "GLINT_CORE_WARN_PENDING_APPLY")
        .unwrap_or_else(|| panic!("no offer in {warnings}"));
    let message = offer["message"].as_str().unwrap();
    assert!(
        message.contains("test.wallpaper/image") && message.contains("glint recover"),
        "{message}"
    );

    // Until it is accepted another change is refused and says what to do.
    let refused = home.json(&["theme", "use", "default"], ROLLBACK_INCOMPLETE)["error"].clone();
    assert_eq!(refused["code"], "GLINT_APPLY_RECOVERY_REQUIRED");
    let hint = refused["details"]["hint"].as_str().unwrap();
    assert!(hint.contains("glint recover"), "{hint}");

    let error = home.json(&["recover"], ROLLBACK_INCOMPLETE)["error"].clone();
    assert_incomplete(&error, "daemon");
    assert_eq!(active(&home), before);
    home.json(&["theme", "use", "default"], OK);
    let nothing = home.data(&["recover"], "applyRecovery");
    assert_eq!(nothing["recovered"], false);
    assert_eq!(nothing["route"], "daemon");

    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");
}

fn assert_incomplete(error: &Value, route: &str) {
    assert_eq!(error["kind"], "rollback-incomplete");
    assert_eq!(error["code"], "GLINT_APPLY_ROLLBACK_INCOMPLETE");
    let details = &error["details"];
    assert_eq!(details["taxonomy"], "rollback-incomplete");
    assert_eq!(details["route"], route);
    assert_eq!(details["restored"], json!([]));
    assert_eq!(
        details["notRestored"],
        json!([{ "adapter": "test.wallpaper", "setting": "image", "reason": "adapter-missing" }])
    );
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("test.wallpaper/image (adapter-missing)"),
        "{message}"
    );
}
