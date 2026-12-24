//! Updating a theme from its source (INS-008): nothing changes without the
//! user's approval, a new permission needs its own, the old release stays, and
//! an update that fails anywhere leaves everything as it was.
//!
//! The packages are synthetic and handed over as if they had been downloaded;
//! `apps/cli/tests/source_update.rs` really downloads them. Run with
//! `cargo test -p glint-daemon --test source_update`.

mod support;

use std::collections::BTreeSet;
use std::path::Path;

use glint_daemon::{
    ApplyRequest, ApplyTarget, BUNDLED_DEFAULT_THEME, Daemon, DaemonError, DaemonService,
    ErrorCode, RemoteOrigin, ThemeOperation, ThemeOutcome, UpdateApproval, UpdateRequest,
    UpdateReview, UpdateTo,
};
use glint_installer::{FaultPoint, Installer, SurfaceHost};
use glint_permissions::GrantTarget;
use glint_schema::PackageOrigin;
use glint_sources::stage_download;
use support::*;

const READ: &str = "system.audio.read";
const WRITE: &str = "system.audio.write";
const MEDIA: &str = "system.media.read";

/// Opens nothing, or fails to.
struct Surfaces(Result<(), String>);

impl SurfaceHost for Surfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        self.0.clone()
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

fn origin(repository: &str) -> RemoteOrigin {
    RemoteOrigin::Git {
        url: format!("https://example.org/{repository}.git"),
        reference: None,
        subpath: None,
        commit: "0".repeat(40),
    }
}

fn install(home: &Home, archive: &Path, from: &RemoteOrigin) -> String {
    let mut installer = Installer::open(&home.paths).unwrap();
    let staged = stage_download(archive, from, &installer.staging_root()).unwrap();
    installer
        .install(staged.candidate, staged.origin)
        .unwrap()
        .digest
}

/// Record what the user allowed an installed release, as a consent dialog would.
fn allow(home: &Home, archive: &Path, from: &RemoteOrigin, profile: &str, allowed: &[&str]) {
    let mut installer = Installer::open(&home.paths).unwrap();
    let staged = stage_download(archive, from, &installer.staging_root()).unwrap();
    let origin: PackageOrigin = glint_installer::package_origin(&staged.origin).unwrap();
    GrantTarget::from_candidate(&staged.candidate, &origin)
        .unwrap()
        .record_consent(installer.storage_mut(), profile, allowed)
        .unwrap();
}

fn request(theme: &str, archive: &Path, from: &RemoteOrigin) -> UpdateRequest {
    UpdateRequest {
        theme: theme.to_owned(),
        to: UpdateTo::Package {
            path: archive.to_path_buf(),
            origin: from.clone(),
        },
        approval: None,
    }
}

fn back() -> UpdateRequest {
    UpdateRequest {
        theme: MONO.to_owned(),
        to: UpdateTo::Previous,
        approval: None,
    }
}

fn revoke(daemon: &mut Daemon, theme: &str, capability: &str) {
    let operation = ThemeOperation::PermissionRevoke {
        theme: theme.to_owned(),
        capability: capability.to_owned(),
        profile: Some("default".to_owned()),
    };
    match daemon.theme_operation(operation).unwrap() {
        ThemeOutcome::PermissionRevoked { revoked, .. } => assert!(revoked, "{capability}"),
        other => panic!("expected a revocation, got {other:?}"),
    }
}

fn approved(request: &UpdateRequest, digest: &str, permissions: &[&str]) -> UpdateRequest {
    UpdateRequest {
        approval: Some(UpdateApproval {
            digest: digest.to_owned(),
            permissions: permissions.iter().map(|id| (*id).to_owned()).collect(),
        }),
        ..request.clone()
    }
}

fn look(daemon: &mut Daemon, request: &UpdateRequest) -> Result<UpdateReview, DaemonError> {
    match daemon.theme_operation(ThemeOperation::Update(request.clone()))? {
        ThemeOutcome::Updated(review) => Ok(*review),
        other => panic!("expected a review, got {other:?}"),
    }
}

fn apply(
    daemon: &mut Daemon,
    request: UpdateRequest,
    surfaces: Result<(), String>,
) -> Result<UpdateReview, DaemonError> {
    let desired = daemon.plan_apply(ApplyRequest::new(ApplyTarget::Update(request)))?;
    match daemon.apply(desired, false, &mut Surfaces(surfaces))? {
        ThemeOutcome::Updated(review) => Ok(*review),
        other => panic!("expected an update, got {other:?}"),
    }
}

/// Everything an update could change: the releases, and per profile its base
/// release, revision, locked releases and grants.
#[derive(Debug, PartialEq)]
struct State {
    installed: Vec<String>,
    active: Option<String>,
    profiles: Vec<(String, u64, Vec<String>)>,
    grants: Vec<(String, String, String)>,
    staging: usize,
}

fn state(home: &Home, installer: &Installer) -> State {
    let installed = installer.installed().unwrap();
    for package in &installed {
        installer.verify(&package.digest).unwrap();
    }
    State {
        installed: installed.into_iter().map(|p| p.digest).collect(),
        active: installer.active_theme().unwrap().map(|a| a.package_digest),
        profiles: installer
            .profiles()
            .unwrap()
            .into_iter()
            .map(|p| {
                let locked = p.locked.iter().map(|r| format!("{r:?}")).collect();
                (p.profile.id, p.revision, locked)
            })
            .collect(),
        grants: installer
            .grants()
            .unwrap()
            .into_iter()
            .map(|g| (g.profile_id, g.digest, g.capability))
            .collect(),
        staging: std::fs::read_dir(home.paths.staging_dir()).unwrap().count(),
    }
}

fn granted(installer: &Installer, profile: &str, digest: &str) -> BTreeSet<String> {
    installer.granted_capabilities(profile, digest).unwrap()
}

fn ids(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

/// `mono` 1.0.0 active in `default` with one permission allowed there, the base
/// of `work` too, where nothing is allowed; and `mono` 1.1.0 on its server.
struct Fixture {
    home: Home,
    from: RemoteOrigin,
    old: String,
    newer: std::path::PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let home = Home::new();
        let from = origin("mono");
        let archive = home.pack(MONO, "1.0.0", &["panel"], &[READ, MEDIA]);
        let old = install(&home, &archive, &from);
        {
            let mut installer = Installer::open(&home.paths).unwrap();
            installer.activate("default", &old).unwrap();
            installer.create_profile("work", &old).unwrap();
        }
        allow(&home, &archive, &from, "default", &[READ]);
        let newer = home.pack(MONO, "1.1.0", &["panel"], &[READ, WRITE]);
        Self {
            home,
            from,
            old,
            newer,
        }
    }

    fn daemon(&self) -> Daemon {
        let mut daemon = Daemon::new(host(&["surface.panel"]));
        boot(&mut daemon, &self.home.paths);
        daemon
    }

    fn state(&self, daemon: &Daemon) -> State {
        state(&self.home, daemon.installer().unwrap())
    }
}

#[test]
fn a_new_permission_needs_its_own_approval() {
    let fixture = Fixture::new();
    let mut daemon = fixture.daemon();
    let before = fixture.state(&daemon);

    let request = request(MONO, &fixture.newer, &fixture.from);
    let shown = look(&mut daemon, &request).unwrap();
    assert!(!shown.applied);
    assert_eq!(shown.from.version, "1.0.0");
    assert_eq!(shown.to.version, "1.1.0");
    assert_eq!(shown.added, [WRITE]);
    assert_eq!(shown.removed, [MEDIA]);
    assert_eq!(shown.kept, [READ]);
    let profiles: Vec<(&str, bool)> = shown
        .profiles
        .iter()
        .map(|profile| (profile.profile_id.as_str(), profile.active))
        .collect();
    assert_eq!(profiles, [("default", true), ("work", false)]);
    assert_eq!(fixture.state(&daemon), before, "looking changes nothing");

    // A yes to the update alone is not a yes to the permission, and neither
    // is one to another release or another permission.
    let digest = shown.to.digest.clone();
    let refuse = |daemon: &mut Daemon, request, code: ErrorCode| {
        let error = apply(daemon, request, Ok(())).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert_eq!(fixture.state(daemon), before, "{error}");
        error
    };
    let missing = refuse(
        &mut daemon,
        approved(&request, &digest, &[READ]),
        ErrorCode::PermissionNotApproved,
    );
    assert!(missing.to_string().contains(WRITE), "{missing}");
    refuse(
        &mut daemon,
        approved(&request, &digest, &[READ, WRITE, MEDIA]),
        ErrorCode::InvalidRequest,
    );
    let other = refuse(
        &mut daemon,
        approved(&request, &fixture.old, &[READ, WRITE]),
        ErrorCode::OperationFailed,
    );
    assert_eq!(
        other.install_error().unwrap().code().as_str(),
        "GLINT_INSTALL_NOT_AS_REVIEWED"
    );

    let done = apply(
        &mut daemon,
        approved(&request, &digest, &[READ, WRITE]),
        Ok(()),
    )
    .unwrap();
    assert!(done.applied);
    let after = fixture.state(&daemon);
    assert_eq!(after.active.as_deref(), Some(digest.as_str()));
    assert!(after.installed.contains(&fixture.old), "{after:?}");
    let installer = daemon.installer().unwrap();
    // What was allowed in one profile is not allowed in the other.
    assert_eq!(granted(installer, "default", &digest), ids(&[READ, WRITE]));
    assert_eq!(granted(installer, "work", &digest), ids(&[WRITE]));
    assert_eq!(granted(installer, "default", &fixture.old), ids(&[READ]));
    for profile in installer.profiles().unwrap() {
        let base = profile.profile.base_theme.unwrap();
        assert_eq!(base.version.to_string(), "1.1.0", "{}", profile.profile.id);
        assert_eq!(profile.locked.len(), 1);
    }
}

#[test]
fn going_back_restores_the_release_and_what_it_was_allowed() {
    let fixture = Fixture::new();
    let mut daemon = fixture.daemon();
    let back = back();
    let nothing = look(&mut daemon, &back).unwrap_err();
    assert_eq!(nothing.code(), ErrorCode::NoEarlierRelease);

    let request = request(MONO, &fixture.newer, &fixture.from);
    let digest = look(&mut daemon, &request).unwrap().to.digest;
    let all = approved(&request, &digest, &[READ, WRITE]);
    apply(&mut daemon, all.clone(), Ok(())).unwrap();

    let shown = look(&mut daemon, &back).unwrap();
    assert_eq!(shown.to.digest, fixture.old);
    assert!(shown.added.is_empty());
    assert_eq!(shown.kept, [READ]);
    assert!(shown.restored.is_empty());
    let undone = apply(&mut daemon, approved(&back, &fixture.old, &[READ]), Ok(())).unwrap();
    assert_eq!(undone.from.digest, digest);
    let state = fixture.state(&daemon);
    assert_eq!(state.active.as_deref(), Some(fixture.old.as_str()));
    let installer = daemon.installer().unwrap();
    assert_eq!(granted(installer, "default", &fixture.old), ids(&[READ]));
    assert_eq!(granted(installer, "work", &fixture.old), ids(&[]));
    assert!(state.installed.contains(&digest), "it can be tried again");
    assert_eq!(
        look(&mut daemon, &back).unwrap_err().code(),
        ErrorCode::NoEarlierRelease
    );

    // Trying it again works although the release is there already. Once the
    // earlier one is removed, nothing leads back.
    let again = UpdateRequest {
        theme: format!("{MONO}@1.0.0"),
        ..all
    };
    apply(&mut daemon, again, Ok(())).unwrap();
    daemon
        .theme_operation(ThemeOperation::Remove {
            theme: fixture.old.clone(),
            fallback: false,
        })
        .unwrap();
    assert_eq!(
        look(&mut daemon, &back).unwrap_err().code(),
        ErrorCode::NoEarlierRelease
    );
}

/// A permission that was taken back from the newer release stays off, and one
/// that the newer release did not ask for comes back only with a yes to it.
#[test]
fn going_back_switches_no_permission_on_unseen() {
    for yes in [false, true] {
        let fixture = Fixture::new();
        // Consent is replaced as a whole: both were allowed in `default`.
        let archive = fixture.home.tmp.path().join(format!("{MONO}-1.0.0.glint"));
        allow(
            &fixture.home,
            &archive,
            &fixture.from,
            "default",
            &[READ, MEDIA],
        );
        let mut daemon = fixture.daemon();
        let request = request(MONO, &fixture.newer, &fixture.from);
        let digest = look(&mut daemon, &request).unwrap().to.digest;
        let all = approved(&request, &digest, &[READ, WRITE]);
        apply(&mut daemon, all, Ok(())).unwrap();
        revoke(&mut daemon, &digest, READ);
        let before = fixture.state(&daemon);

        // The short way to the theme before cannot ask, so it is refused.
        let error = daemon
            .plan_apply(ApplyRequest::new(ApplyTarget::Previous))
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::PermissionNotApproved);
        for permission in [READ, MEDIA] {
            assert!(error.to_string().contains(permission), "{error}");
        }

        let shown = look(&mut daemon, &back()).unwrap();
        assert!(shown.added.is_empty() && shown.kept.is_empty(), "{shown:?}");
        assert_eq!(shown.restored, [MEDIA]);
        // The one that was taken back cannot come along.
        let error = apply(
            &mut daemon,
            approved(&back(), &fixture.old, &[READ, MEDIA]),
            Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidRequest);
        // A way back that fails changes nothing, the consent included.
        let answer: &[&str] = if yes { &[MEDIA] } else { &[] };
        let answered = approved(&back(), &fixture.old, answer);
        apply(&mut daemon, answered.clone(), Err("no window".to_owned())).unwrap_err();
        assert_eq!(fixture.state(&daemon), before);

        let undone = apply(&mut daemon, answered, Ok(())).unwrap();
        assert_eq!(undone.restored, answer);
        let installer = daemon.installer().unwrap();
        assert_eq!(granted(installer, "default", &fixture.old), ids(answer));
        assert_eq!(granted(installer, "work", &fixture.old), ids(&[]));
    }
}

/// Two profiles that come to a release from different ones go back to where
/// each of them was.
#[test]
fn each_profile_goes_back_to_its_own_release() {
    let fixture = Fixture::new();
    let middle = fixture.home.pack(MONO, "1.0.5", &["panel"], &[READ]);
    let middle = install(&fixture.home, &middle, &fixture.from);
    Installer::open(&fixture.home.paths)
        .unwrap()
        .create_profile("other", &middle)
        .unwrap();
    let mut daemon = fixture.daemon();
    let base = |daemon: &Daemon, profile: &str| {
        let profiles = daemon.installer().unwrap().profiles().unwrap();
        let found = profiles.iter().find(|p| p.profile.id == profile).unwrap();
        found
            .profile
            .base_theme
            .as_ref()
            .unwrap()
            .version
            .to_string()
    };
    for from in [&middle, &fixture.old] {
        let request = request(from, &fixture.newer, &fixture.from);
        let shown = look(&mut daemon, &request).unwrap();
        let digest = shown.to.digest;
        if shown.profiles.iter().any(|profile| profile.active) {
            let all = approved(&request, &digest, &[READ, WRITE]);
            apply(&mut daemon, all, Ok(())).unwrap();
        } else {
            look(&mut daemon, &approved(&request, &digest, &[WRITE])).unwrap();
        }
    }
    for profile in ["default", "work", "other"] {
        assert_eq!(base(&daemon, profile), "1.1.0", "{profile}");
    }

    let first = apply(
        &mut daemon,
        approved(&back(), &fixture.old, &[READ]),
        Ok(()),
    )
    .unwrap();
    assert_eq!(first.profiles.len(), 2);
    assert_eq!(base(&daemon, "default"), "1.0.0");
    assert_eq!(base(&daemon, "work"), "1.0.0");
    assert_eq!(base(&daemon, "other"), "1.1.0");
    look(&mut daemon, &approved(&back(), &middle, &[])).unwrap();
    assert_eq!(base(&daemon, "other"), "1.0.5");
    assert_eq!(
        look(&mut daemon, &back()).unwrap_err().code(),
        ErrorCode::NoEarlierRelease
    );
}

#[test]
fn only_a_newer_release_from_the_same_source_is_an_update() {
    let fixture = Fixture::new();
    let mut daemon = fixture.daemon();
    let before = fixture.state(&daemon);
    let home = &fixture.home;
    let older = home.pack(MONO, "0.9.0", &["panel"], &[]);
    let same = home.pack(MONO, "1.0.0", &["panel", "dock"], &[]);
    let other = home.pack(GLASS, "1.1.0", &["panel"], &[]);
    for (name, archive, from) in [
        ("older", &older, &fixture.from),
        ("same version", &same, &fixture.from),
        ("another theme", &other, &fixture.from),
        ("another source", &fixture.newer, &origin("impostor")),
    ] {
        let error = look(&mut daemon, &request(MONO, archive, from)).unwrap_err();
        assert_eq!(error.code(), ErrorCode::NotAnUpdate, "{name}: {error}");
        assert_eq!(fixture.state(&daemon), before, "{name}");
    }
}

#[test]
fn an_update_whose_surfaces_do_not_open_leaves_everything_as_it_was() {
    let fixture = Fixture::new();
    let mut daemon = fixture.daemon();
    let before = fixture.state(&daemon);
    let request = request(MONO, &fixture.newer, &fixture.from);
    let digest = look(&mut daemon, &request).unwrap().to.digest;
    let error = apply(
        &mut daemon,
        approved(&request, &digest, &[READ, WRITE]),
        Err("no window".to_owned()),
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::ApplyFailed);
    assert_eq!(fixture.state(&daemon), before);

    // Nor does it change what a newer release that is there already may do.
    let all = approved(&request, &digest, &[READ, WRITE]);
    apply(&mut daemon, all, Ok(())).unwrap();
    let undo = approved(&back(), &fixture.old, &[READ]);
    apply(&mut daemon, undo, Ok(())).unwrap();
    let again = UpdateRequest {
        theme: fixture.old.clone(),
        ..approved(&request, &digest, &[WRITE])
    };
    let before = fixture.state(&daemon);
    apply(&mut daemon, again, Err("no window".to_owned())).unwrap_err();
    assert_eq!(fixture.state(&daemon), before);
}

/// A theme that needs what this computer does not have is not switched to.
#[test]
fn an_update_that_cannot_run_here_is_refused() {
    let fixture = Fixture::new();
    let mut daemon = fixture.daemon();
    let before = fixture.state(&daemon);
    let dir = fixture.home.tmp.path().join("needy");
    write_theme(&dir, MONO, "2.0.0", &["panel"], &[WRITE]);
    let archive = fixture.home.tmp.path().join("needy.glint");
    glint_package::pack_directory(&dir, &archive).unwrap();
    let request = request(MONO, &archive, &fixture.from);
    let shown = look(&mut daemon, &request).unwrap();
    assert!(shown.to.advisory.is_err(), "it says so before");
    let error = apply(
        &mut daemon,
        approved(&request, &shown.to.digest, &[WRITE]),
        Ok(()),
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::ThemeIncompatible);
    assert_eq!(fixture.state(&daemon), before);

    // Nor for a profile that is not active: it could not be used any more.
    drop(daemon);
    {
        let mut installer = Installer::open(&fixture.home.paths).unwrap();
        let default = installer.ensure_bundled(&BUNDLED_DEFAULT_THEME).unwrap();
        installer.use_theme(&default.digest).unwrap();
    }
    let mut daemon = fixture.daemon();
    let before = fixture.state(&daemon);
    let error = look(&mut daemon, &approved(&request, &shown.to.digest, &[WRITE])).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ThemeIncompatible);
    assert_eq!(fixture.state(&daemon), before);
}

/// A crash at any step leaves the old release in every profile, and the update
/// can be made after the next start.
#[test]
fn a_crash_during_an_update_keeps_the_old_release() {
    for point in [
        FaultPoint::InstallAfterMove,
        FaultPoint::ApplyAfterJournal,
        FaultPoint::ApplyBeforeCommit,
    ] {
        let fixture = Fixture::new();
        let request = request(MONO, &fixture.newer, &fixture.from);
        let digest = {
            let mut daemon = Daemon::new(host(&["surface.panel"]))
                .with_fault_injector(move |at: FaultPoint| at == point);
            boot(&mut daemon, &fixture.home.paths);
            let digest = look(&mut daemon, &request).unwrap().to.digest;
            let all = approved(&request, &digest, &[READ, WRITE]);
            apply(&mut daemon, all, Ok(())).unwrap_err();
            digest
        };
        let mut daemon = fixture.daemon();
        let after = fixture.state(&daemon);
        assert_eq!(after.active.as_deref(), Some(fixture.old.as_str()));
        assert_eq!(after.staging, 0, "{point:?}");
        for profile in daemon.installer().unwrap().profiles().unwrap() {
            let base = profile.profile.base_theme.unwrap();
            assert_eq!(base.version.to_string(), "1.0.0", "{point:?}");
        }
        // The new release may be there already, unused, so its ID alone does
        // not say which one is meant.
        let again = UpdateRequest {
            theme: fixture.old.clone(),
            ..approved(&request, &digest, &[READ, WRITE])
        };
        assert!(apply(&mut daemon, again, Ok(())).unwrap().applied);
    }
}

/// A theme nobody uses is only put beside the old release.
#[test]
fn an_unused_theme_is_updated_beside_the_old_release() {
    let home = Home::new();
    let from = origin("glass");
    let archive = home.pack(GLASS, "1.0.0", &["dock"], &[]);
    let old = install(&home, &archive, &from);
    let newer = home.pack(GLASS, "1.1.0", &["dock"], &[]);
    let mut daemon = Daemon::new(host(&[]));
    boot(&mut daemon, &home.paths);
    let request = request(GLASS, &newer, &from);
    let shown = look(&mut daemon, &request).unwrap();
    assert!(shown.profiles.is_empty());
    let done = look(&mut daemon, &approved(&request, &shown.to.digest, &[])).unwrap();
    assert!(done.applied);
    let installer = daemon.installer().unwrap();
    let installed: BTreeSet<String> = installer
        .installed()
        .unwrap()
        .into_iter()
        .map(|package| package.digest)
        .collect();
    assert_eq!(installed, BTreeSet::from([old, shown.to.digest]));
    assert_eq!(installer.active_theme().unwrap(), None);
}
