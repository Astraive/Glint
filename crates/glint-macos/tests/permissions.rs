//! MAC-005: the controls that need a macOS permission, with a synthetic user
//! who answers, or does not. No question of macOS is shown. On macOS the real
//! decisions are read as well, without asking.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use glint_macos::SystemEvents;
use glint_macos::permission::{Consent, ConsentSource, Permission};
use glint_platform::{Availability, CapabilityError, CapabilityErrorCode};
use glint_system::tool::Tool;

/// The decisions, and the questions that were shown.
#[derive(Clone)]
struct User(Arc<Mutex<(Consent, Consent, Vec<Permission>)>>);

impl User {
    fn who(automation: Consent, accessibility: Consent) -> Self {
        Self(Arc::new(Mutex::new((
            automation,
            accessibility,
            Vec::new(),
        ))))
    }
    fn questions(&self) -> Vec<Permission> {
        self.0.lock().unwrap().2.clone()
    }
}

impl ConsentSource for User {
    fn state(&self, permission: Permission) -> Consent {
        let decisions = self.0.lock().unwrap();
        match permission {
            Permission::Automation => decisions.0,
            Permission::Accessibility => decisions.1,
        }
    }
    fn ask(&self, permission: Permission) -> Consent {
        self.0.lock().unwrap().2.push(permission);
        // The window is open; nobody has answered yet.
        self.state(permission)
    }
}

/// Stands in for `osascript`: notes that it ran and prints a list.
struct Scripts {
    dir: tempfile::TempDir,
}

impl Scripts {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let script = "#!/bin/sh\necho run >> \"$(dirname \"$0\")/runs\"\n\
                      echo '[{\"process\":7,\"application\":\"Synthetic\",\"titles\":[\"One\",null]}]'\n";
        let path = dir.path().join("osascript");
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }
    fn tool(&self) -> Tool {
        Tool::new(self.dir.path().join("osascript"), Vec::new())
    }
    fn runs(&self) -> usize {
        let path: PathBuf = self.dir.path().join("runs");
        fs::read_to_string(path).map_or(0, |runs| runs.lines().count())
    }
}

fn refused(result: Result<impl std::fmt::Debug, CapabilityError>, page: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::PermissionRequired);
    assert!(
        error
            .message()
            .contains(&format!("Privacy & Security > {page}")),
        "{error}"
    );
}

#[test]
fn a_denied_permission_disables_the_control_and_is_not_asked_for_again() {
    let user = User::who(Consent::Denied, Consent::Denied);
    let scripts = Scripts::new();
    let events = SystemEvents::new(user.clone(), scripts.tool());
    for _ in 0..3 {
        assert_eq!(
            events.power_availability(),
            Availability::PermissionRequired
        );
        assert_eq!(
            events.windows_availability(),
            Availability::PermissionRequired
        );
        refused(events.sleep(), "Automation");
        refused(events.shut_down(), "Automation");
        refused(events.windows(), "Automation");
        refused(events.focus(7), "Automation");
    }
    assert!(user.questions().is_empty());
    assert_eq!(scripts.runs(), 0, "nothing was controlled");
}

#[test]
fn an_open_permission_is_asked_for_once_per_session_and_only_on_use() {
    let user = User::who(Consent::Open, Consent::Open);
    let scripts = Scripts::new();
    let events = SystemEvents::new(user.clone(), scripts.tool());
    for _ in 0..3 {
        assert!(!events.power_availability().is_usable());
        assert!(!events.windows_availability().is_usable());
    }
    assert!(user.questions().is_empty(), "looking does not ask");
    for _ in 0..3 {
        refused(events.sleep(), "Automation");
        refused(events.windows(), "Automation");
    }
    assert_eq!(user.questions(), [Permission::Automation]);

    // The user allows the first; now the second one is asked for, once.
    user.0.lock().unwrap().0 = Consent::Granted;
    for _ in 0..3 {
        refused(events.windows(), "Accessibility");
    }
    assert_eq!(
        user.questions(),
        [Permission::Automation, Permission::Accessibility]
    );
    assert_eq!(scripts.runs(), 0);

    user.0.lock().unwrap().1 = Consent::Granted;
    assert_eq!(events.windows_availability(), Availability::Supported);
    let windows = events.windows().unwrap();
    assert_eq!(windows[0].process, 7);
    // A window without a title does not cost the whole list.
    assert_eq!(windows[0].titles, [Some("One".to_owned()), None]);
    events.sleep().unwrap();
    assert_eq!(scripts.runs(), 2);
    assert_eq!(user.questions().len(), 2);
}

/// Reads the decisions of this Mac. It shows no question and controls nothing.
#[cfg(target_os = "macos")]
#[test]
fn the_real_decisions_can_be_read_without_a_question() {
    let events = glint_macos::system_events();
    println!("power: {:?}", events.power_availability());
    println!("windows: {:?}", events.windows_availability());
}
