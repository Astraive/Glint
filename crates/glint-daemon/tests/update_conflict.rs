//! What a theme update does to a profile's surfaces, before and after it is
//! made (PRF-007): a surface that the new version no longer has comes from the
//! base theme or the default theme, the preview says so, and the profile stays
//! as it is until the user approves.
//!
//! Run with `cargo test -p glint-daemon --test update_conflict`.

mod support;

use glint_daemon::{
    ApplyRequest, ApplyTarget, Daemon, DaemonService, RemoteOrigin, ThemeOperation, ThemeOutcome,
    UpdateApproval, UpdateRequest, UpdateReview, UpdateTo,
};
use glint_installer::{Installer, SurfaceHost};
use glint_profiles::SurfaceEffect;
use glint_sources::stage_download;
use support::*;

struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

fn origin(id: &str) -> RemoteOrigin {
    RemoteOrigin::Artifact {
        url: format!("https://example.org/{id}.glint"),
    }
}

/// The profile `work`, active: base `mono` 1.0.0 (panel and dock), dock from
/// `glassdock` 1.1.0.
fn mixed(home: &Home) -> Daemon {
    let mut installer = Installer::open(&home.paths).unwrap();
    for (id, version) in [(MONO, "1.0.0"), (GLASS, "1.1.0")] {
        let archive = home.pack(id, version, &["panel", "dock"], &[]);
        let staged = stage_download(&archive, &origin(id), &installer.staging_root()).unwrap();
        installer.install(staged.candidate, staged.origin).unwrap();
    }
    drop(installer);
    let mut daemon = Daemon::new(host(&["surface.panel", "surface.dock"]));
    boot(&mut daemon, &home.paths);
    let plan = daemon
        .plan_apply(ApplyRequest::new(ApplyTarget::Profile(Box::new(mix()))))
        .unwrap();
    daemon.apply(plan, false, &mut NoSurfaces).unwrap();
    daemon
}

fn update(home: &Home, id: &str, version: &str, surfaces: &[&str]) -> UpdateRequest {
    UpdateRequest {
        theme: id.to_owned(),
        to: UpdateTo::Package {
            path: home.pack(id, version, surfaces, &[]),
            origin: origin(id),
        },
        approval: None,
    }
}

fn look(daemon: &mut Daemon, request: &UpdateRequest) -> UpdateReview {
    match daemon.theme_operation(ThemeOperation::Update(request.clone())) {
        Ok(ThemeOutcome::Updated(review)) => *review,
        other => panic!("expected a review, got {other:?}"),
    }
}

fn approve(daemon: &mut Daemon, request: &UpdateRequest, digest: &str) -> UpdateReview {
    let request = UpdateRequest {
        approval: Some(UpdateApproval {
            digest: digest.to_owned(),
            permissions: Vec::new(),
        }),
        ..request.clone()
    };
    let plan = daemon
        .plan_apply(ApplyRequest::new(ApplyTarget::Update(request)))
        .unwrap();
    match daemon.apply(plan, false, &mut NoSurfaces).unwrap() {
        ThemeOutcome::Updated(review) => *review,
        other => panic!("expected an update, got {other:?}"),
    }
}

/// `(surface, before, after, effect)` in the only profile of `review`. The
/// default theme is named without its version.
fn changes(review: &UpdateReview) -> Vec<(&str, &str, &str, SurfaceEffect)> {
    assert_eq!(review.profiles.len(), 1);
    fn name(label: &Option<String>) -> &str {
        let label = label.as_deref().unwrap_or("nothing");
        label
            .strip_prefix("official.default@")
            .map_or(label, |_| "default")
    }
    review.profiles[0]
        .surfaces
        .iter()
        .filter(|change| ["dock", "panel"].contains(&change.surface.as_str()))
        .map(|change| {
            (
                change.surface.as_str(),
                name(&change.before),
                name(&change.after),
                change.effect,
            )
        })
        .collect()
}

fn supplied(daemon: &mut Daemon) -> Vec<(String, String)> {
    let selection = daemon.select_theme().unwrap();
    presented(&selection)
        .into_iter()
        .filter(|(surface, _)| ["dock", "panel"].contains(surface))
        .map(|(surface, page)| (surface.to_owned(), page.to_owned()))
        .collect()
}

#[test]
fn a_base_theme_that_loses_a_surface_falls_back_to_the_default() {
    let home = Home::new();
    let mut daemon = mixed(&home);
    let work = |daemon: &Daemon| {
        let installer = daemon.installer().unwrap();
        (
            installer.profile_state("work").unwrap(),
            installer.installed().unwrap().len(),
        )
    };
    let before = work(&daemon);
    let shown_before = supplied(&mut daemon);

    let request = update(&home, MONO, "2.0.0", &["dock"]);
    let review = look(&mut daemon, &request);
    let mono = "dev.example.mono@1.0.0";
    let glass = "dev.example.glassdock@1.1.0";
    let expected = [
        ("dock", glass, glass, SurfaceEffect::Unchanged),
        ("panel", mono, "default", SurfaceEffect::Replaced),
    ];
    assert_eq!(changes(&review), expected);
    // Not approved: the profile, its lock and what is shown stay.
    assert_eq!(work(&daemon), before);
    assert_eq!(supplied(&mut daemon), shown_before);

    let done = approve(&mut daemon, &request, &review.to.digest);
    assert_eq!(changes(&done), expected, "what was shown is what was done");
    let now = supplied(&mut daemon);
    assert_eq!(now[0], shown_before[0], "the dock is another theme's");
    assert_eq!(now[1].0, "panel");
    assert!(!now[1].1.starts_with(MONO), "{now:?}");
}

#[test]
fn an_override_that_loses_its_surface_falls_back_to_the_base_theme() {
    let home = Home::new();
    let mut daemon = mixed(&home);
    let request = update(&home, GLASS, "2.0.0", &["panel"]);
    let review = look(&mut daemon, &request);
    let mono = "dev.example.mono@1.0.0";
    let glass = "dev.example.glassdock@1.1.0";
    assert_eq!(
        changes(&review),
        [
            ("dock", glass, mono, SurfaceEffect::Replaced),
            ("panel", mono, mono, SurfaceEffect::Unchanged),
        ]
    );
    approve(&mut daemon, &request, &review.to.digest);
    assert_eq!(supplied(&mut daemon)[0].1, format!("{MONO}/dock.html"));
    // It is also said after the update, until the profile stops asking.
    let selection = daemon.select_theme().unwrap();
    let dock = selection
        .resolution
        .surfaces
        .iter()
        .find(|report| report.surface == "dock")
        .unwrap();
    let fallback = dock.fallback.as_ref().unwrap();
    assert_eq!(fallback.from, "dev.example.glassdock@2.0.0");
    assert_eq!(fallback.reason, "not-provided");
}

/// A surface that the new version has too comes from it, also one that is new.
#[test]
fn a_surface_that_stays_comes_from_the_new_release() {
    let home = Home::new();
    let mut daemon = mixed(&home);
    let request = update(&home, MONO, "1.1.0", &["panel", "dock", "launcher"]);
    let review = look(&mut daemon, &request);
    let new = "dev.example.mono@1.1.0";
    assert!(changes(&review).contains(&(
        "panel",
        "dev.example.mono@1.0.0",
        new,
        SurfaceEffect::Updated
    )));
    let launcher = review.profiles[0]
        .surfaces
        .iter()
        .find(|change| change.surface == "launcher")
        .unwrap();
    assert_eq!(launcher.after.as_deref(), Some(new));
    assert_eq!(launcher.blocked.as_deref(), Some("surface.launcher"));
}

/// The release a profile is locked to stays, whatever becomes of its source:
/// it cannot be removed until the profile moves on.
#[test]
fn a_locked_release_stays_until_the_profile_moves_on() {
    let home = Home::new();
    let mut daemon = mixed(&home);
    let remove = |daemon: &mut Daemon| {
        daemon.theme_operation(ThemeOperation::Remove {
            theme: format!("{MONO}@1.0.0"),
            fallback: false,
        })
    };
    let error = remove(&mut daemon).unwrap_err();
    assert_eq!(
        error.install_error().unwrap().code().as_str(),
        "GLINT_INSTALL_IN_USE"
    );
    let request = update(&home, MONO, "1.1.0", &["panel", "dock"]);
    let digest = look(&mut daemon, &request).to.digest;
    approve(&mut daemon, &request, &digest);
    remove(&mut daemon).unwrap();
}
