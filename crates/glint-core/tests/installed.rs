//! What the manager's Installed page does, over local IPC against a serving
//! core (MGR-002, MGR-004, INS-009): review a package before it is
//! installed, install exactly what was reviewed, keep it, and remove it with
//! a fallback while a profile uses it.

#[path = "../../glint-package/tests/support/remove_packages.rs"]
mod remove_packages;
mod support;

use std::thread;
use std::time::Duration;

use glint_core::{
    CoreIpc, Daemon, GlintPaths, HeadlessBackend, RuntimeOptions, ShutdownReason, ShutdownSignal,
    headless_runtime, operation_channel,
};
use glint_installer::FaultPoint;
use glint_ipc::{
    CapabilityNoticeRole, CapabilityNoticeStatus, Client, ClientOptions, Endpoint, GlintRequest,
    IpcError, PackageInfo, ResponseBody, ReviewTarget, ThemeReviewReply,
};
use remove_packages::remove_packages;
use support::{Home, write_theme};

const ID: &str = "dev.example.reviewed";

/// Stops the core with the thread that uses it: one that failed would otherwise leave
/// the core serving, and the test without an end.
struct Stops(ShutdownSignal);

impl Drop for Stops {
    fn drop(&mut self) {
        self.0.trigger(ShutdownReason::Requested);
    }
}

/// Not about speed: a hosted Windows can take more than the usual 5 s to answer.
fn connect(paths: &GlintPaths) -> Client {
    let options = ClientOptions::default().with_timeout(Duration::from_secs(60));
    Client::connect_with(&Endpoint::read(paths).unwrap(), options).unwrap()
}

/// The code of the installer or reader behind a refused operation.
fn code(error: &IpcError) -> &str {
    &error.operation().expect("an operation failure").code
}

fn review(client: &mut Client, target: ReviewTarget) -> ThemeReviewReply {
    match client.request(GlintRequest::ThemeReview(target)).unwrap() {
        ResponseBody::ThemeReviewed(review) => *review,
        other => panic!("review reply, got {other:?}"),
    }
}

fn listed(client: &mut Client) -> Vec<PackageInfo> {
    match client.request(GlintRequest::ThemeList).unwrap() {
        ResponseBody::ThemeList(list) => list.packages,
        other => panic!("list reply, got {other:?}"),
    }
}

#[test]
fn a_package_is_reviewed_installed_kept_and_removed_over_ipc() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
    let theme = tmp.path().join("theme");
    write_theme(
        &theme,
        ID,
        "1.0.0",
        &["panel"],
        &["system.audio.write", "surface.panel"],
    );
    let path = theme.to_string_lossy().into_owned();

    let ipc = CoreIpc::new();
    let mut runtime = headless_runtime(RuntimeOptions::with_paths(paths.clone()));
    let ready = runtime.start().unwrap();
    ipc.publish_ready(ready);
    let signal = ShutdownSignal::new();
    let (sender, inbox) = operation_channel();
    let server = ipc.serve_with_operations(&paths, &signal, sender).unwrap();

    let client_paths = paths.clone();
    let stops = Stops(signal.clone());
    let client = thread::spawn(move || {
        let _stops = stops;
        let mut client = connect(&client_paths);

        // The review names every permission with a reason and installs nothing.
        let seen = review(&mut client, ReviewTarget::Path(path.clone()));
        assert_eq!((seen.id.as_str(), seen.version.as_str()), (ID, "1.0.0"));
        assert_eq!(seen.publisher.name, "Fixture Author");
        assert_eq!(seen.signing, "unsigned");
        assert_eq!(seen.origin, "local");
        assert_eq!(seen.source_kind, "local-directory");
        assert_eq!(seen.platforms, ["windows", "linux", "macos"]);
        assert_eq!(seen.host, std::env::consts::OS);
        assert!(!seen.installed);
        let audio = seen
            .permissions
            .iter()
            .find(|permission| permission.id == "system.audio.write")
            .unwrap();
        assert_eq!(audio.role, CapabilityNoticeRole::Required);
        assert!(!audio.granted);
        assert!(
            seen.permissions
                .iter()
                .all(|permission| !permission.reason.is_empty())
        );
        assert_eq!(seen.permissions.len(), 2);
        assert_eq!(seen.surfaces, ["panel"]);
        // The headless host offers neither.
        assert_eq!(seen.capability_notices.len(), 2);
        assert!(
            seen.capability_notices
                .iter()
                .all(|notice| notice.status == CapabilityNoticeStatus::Blocking)
        );
        assert!(listed(&mut client).is_empty());

        // Something else in its place is not installed.
        write_theme(&theme, ID, "1.0.1", &["panel"], &[]);
        let import = |reviewed: &ThemeReviewReply| GlintRequest::ThemeImport {
            path: path.clone(),
            reviewed: Some(reviewed.digest.clone()),
            origin: None,
        };
        let refused = client.request(import(&seen)).unwrap_err();
        assert_eq!(code(&refused), "GLINT_INSTALL_NOT_AS_REVIEWED");
        assert!(listed(&mut client).is_empty());

        let seen = review(&mut client, ReviewTarget::Path(path.clone()));
        let ResponseBody::ThemeImported(imported) = client.request(import(&seen)).unwrap() else {
            panic!("import reply");
        };
        assert_eq!(imported.package.digest, seen.digest);
        assert!(!imported.already_installed);
        let digest = seen.digest.clone();
        let again = review(&mut client, ReviewTarget::Theme(digest.clone()));
        assert!(again.installed);
        assert_eq!(again.digest, digest);

        // An invalid package changes nothing.
        std::fs::write(theme.join("glint.json"), "{").unwrap();
        let invalid = client
            .request(GlintRequest::ThemeReview(ReviewTarget::Path(path)))
            .unwrap_err();
        assert!(code(&invalid).starts_with("GLINT_MANIFEST_"), "{invalid}");
        assert_eq!(listed(&mut client).len(), 1);

        // A pinned release stays until it is unpinned.
        let pin = |pinned| GlintRequest::ThemePin {
            theme: ID.into(),
            pinned,
        };
        let remove = |fallback| GlintRequest::ThemeRemove {
            theme: ID.into(),
            fallback,
        };
        let ResponseBody::ThemePinned(kept) = client.request(pin(true)).unwrap() else {
            panic!("pin reply");
        };
        assert!(kept.package.pinned);
        assert!(listed(&mut client)[0].pinned);
        let refused = client.request(remove(false)).unwrap_err();
        assert_eq!(code(&refused), "GLINT_INSTALL_PINNED");
        client.request(pin(false)).unwrap();

        // Used by the active profile: refused with its name, or removed with
        // the default theme in its place.
        client
            .request(GlintRequest::ThemeUse { theme: ID.into() })
            .unwrap();
        assert_eq!(listed(&mut client)[0].profiles, ["default"]);
        let refused = client.request(remove(false)).unwrap_err();
        assert_eq!(code(&refused), "GLINT_INSTALL_IN_USE");
        assert_eq!(
            refused.operation().unwrap().details["profiles"],
            serde_json::json!(["default"])
        );
        let ResponseBody::ThemeRemoved(removed) = client.request(remove(true)).unwrap() else {
            panic!("remove reply");
        };
        assert_eq!(removed.moved_profiles, ["default"]);
        let ResponseBody::Theme(theme) = client.request(GlintRequest::GetTheme).unwrap() else {
            panic!("theme");
        };
        assert_eq!(theme.theme_id, "official.default");
        let left = listed(&mut client);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].profiles, ["default"]);
        client.shutdown().unwrap();
    });
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    client.join().unwrap();
    assert!(report.is_clean());
    ipc.close("stopped");
    server.stop();
    remove_packages(paths.data_dir());
}

/// Its profiles have moved to the default theme by then, so that is what the
/// core shows and reports, and the answer says which profiles they are.
#[test]
fn a_failed_removal_reports_the_theme_that_is_left() {
    let home = Home::new();
    let daemon =
        Daemon::headless().with_fault_injector(|point| point == FaultPoint::RemoveAfterJournal);
    let mut runtime = home.runtime(daemon, &HeadlessBackend::new());
    let ipc = CoreIpc::new();
    ipc.publish_ready(runtime.start().unwrap());
    home.import(&mut runtime, ID, "1.0.0", &["panel"], &[]);
    let signal = ShutdownSignal::new();
    let (sender, inbox) = operation_channel();
    let server = ipc
        .serve_with_operations(&home.paths, &signal, sender)
        .unwrap();
    let paths = home.paths.clone();
    let stops = Stops(signal.clone());
    let client = thread::spawn(move || {
        let _stops = stops;
        let mut client = connect(&paths);
        client
            .request(GlintRequest::ThemeUse { theme: ID.into() })
            .unwrap();
        let failed = client
            .request(GlintRequest::ThemeRemove {
                theme: ID.into(),
                fallback: true,
            })
            .unwrap_err();
        assert_eq!(code(&failed), "GLINT_INSTALL_INTERRUPTED");
        assert_eq!(
            failed.operation().unwrap().details["movedProfiles"],
            serde_json::json!(["default"])
        );
        assert!(failed.message().contains("no longer use it: default"));
        let ResponseBody::Theme(theme) = client.request(GlintRequest::GetTheme).unwrap() else {
            panic!("theme");
        };
        assert_eq!(theme.theme_id, "official.default");
        assert!(
            listed(&mut client)
                .iter()
                .any(|package| package.id == ID && package.profiles.is_empty())
        );
        client.shutdown().unwrap();
    });
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    client.join().unwrap();
    assert!(report.is_clean());
    ipc.close("stopped");
    server.stop();
    remove_packages(home.paths.data_dir());
}
