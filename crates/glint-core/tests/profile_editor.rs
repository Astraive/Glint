//! What the manager's editor does with a profile (MGR-007, MGR-008): look at an
//! edit before it is saved, save it, and be refused when somebody else changed
//! the profile meanwhile.
//!
//! Run with `cargo test -p glint-core --test profile_editor`.

mod support;

use glint_core::{Daemon, HeadlessBackend, OperationError, ThemeOperation};
use glint_daemon::{ErrorCode, ProfileView, ThemeOutcome};
use glint_schema::{Profile, parse_profile};
use serde_json::{Value, json};
use support::*;

fn view(runtime: &mut TestRuntime, edited: Option<Profile>) -> ProfileView {
    let operation = ThemeOperation::ProfileInspect {
        profile: "work".into(),
        edited: edited.map(Box::new),
    };
    let report = runtime.perform(operation).unwrap();
    assert!(report.theme.is_none(), "looking changes nothing");
    match report.outcome {
        ThemeOutcome::ProfileInspected(view) => *view,
        other => panic!("{other:?}"),
    }
}

/// `profile` with `change` made to its document, as a client edits it.
fn edit(profile: &Profile, change: impl Fn(&mut Value)) -> Profile {
    let mut document = serde_json::from_str(&profile.to_json_string()).unwrap();
    change(&mut document);
    parse_profile(&document.to_string()).unwrap()
}

#[test]
fn an_edit_is_seen_before_it_is_saved_and_saved_as_it_was_seen() {
    let home = Home::new();
    home.activate_mix();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    runtime.start().unwrap();

    let before = view(&mut runtime, None);
    let theme =
        |view: &ProfileView, surface: &str| view.plan.surfaces[surface].theme.key.id().to_owned();
    assert_eq!(theme(&before, "panel"), MONO);
    assert_eq!(theme(&before, "dock"), GLASS);
    assert_eq!(theme(&before, "launcher"), "official.default");
    assert_eq!(before.offered[&format!("{MONO}@1.0.0")], ["dock", "panel"]);

    // The dock from the profile's own theme, a color, and a place on one monitor.
    let edited = edit(&before.profile.profile, |document| {
        document["surfaces"] = json!({});
        document["tokenOverrides"] =
            json!({ "accent.default": "#dddddd", "text.primary": "#151515" });
        document["monitors"] = json!({
            "display-2": { "dock": { "anchor": "left", "margin": 24 } },
            "secondary": { "dock": { "visible": false } }
        });
    });
    let after = view(&mut runtime, Some(edited.clone()));
    assert_eq!(theme(&after, "dock"), MONO);
    assert_eq!(theme(&after, "panel"), MONO, "what was not touched stays");
    assert_eq!(after.plan.tokens["accent.default"].value, "#dddddd");
    assert_eq!(after.plan.tokens["accent.default"].layer.as_str(), "user");
    // Dark text on the dark surfaces is refused, and the page can say so.
    assert_eq!(after.plan.tokens["text.primary"].layer.as_str(), "default");
    assert!(after.plan.diagnostics.iter().any(|found| {
        found.code.as_str() == "GLINT_RESOLVE_TOKEN_LOW_CONTRAST"
            && found.pointer == "/tokenOverrides/text.primary"
    }));
    let dock = &after.plan.surfaces["dock"].monitors;
    assert_eq!(dock["display-2"].placement.margin, 24);
    assert!(!dock["secondary"].visible);
    // The lock it would get: only the releases it still uses.
    assert_eq!(after.profile.locked.len(), 1);

    // Nothing of that has happened.
    assert_eq!(view(&mut runtime, None), before);
    assert_eq!(before.profile.revision, after.profile.revision);

    let report = runtime
        .perform(ThemeOperation::ProfileSave {
            profile: Box::new(edited),
            revision: before.profile.revision,
        })
        .unwrap();
    // It is the active profile, so the desktop changed with it.
    let shown = report.theme.expect("presented again");
    assert_eq!(entries(&shown)[0], ("dock", "dev.example.mono/dock.html"));
    let ThemeOutcome::ProfileChanged { profile, .. } = report.outcome else {
        panic!("a changed profile");
    };
    assert!(profile.active);
    assert_eq!(profile.revision, before.profile.revision + 1);
    let now = view(&mut runtime, None);
    assert_eq!(now.plan, after.plan, "exactly what the preview said");
    assert_eq!(now.profile.locked, after.profile.locked);
}

#[test]
fn an_edit_of_an_older_version_is_refused_and_changes_nothing() {
    let home = Home::new();
    home.activate_mix();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    runtime.start().unwrap();
    // Also for a profile that is not in use.
    runtime
        .perform(ThemeOperation::ProfileCreate {
            profile: "quiet".into(),
            theme: Some(MONO.into()),
        })
        .unwrap();

    let first = view(&mut runtime, None);
    let edited = edit(&first.profile.profile, |document| {
        document["tokenOverrides"] = json!({ "space.md": "10px" });
    });
    let save = |revision| ThemeOperation::ProfileSave {
        profile: Box::new(edited.clone()),
        revision,
    };
    runtime.perform(save(first.profile.revision)).unwrap();
    let after = view(&mut runtime, None);
    let refused = runtime.perform(save(first.profile.revision)).unwrap_err();
    assert!(
        matches!(&refused, OperationError::Daemon(error) if error.code() == ErrorCode::InvalidRequest),
        "{refused}"
    );
    assert_eq!(view(&mut runtime, None), after);

    let quiet = edit(&edited, |document| document["id"] = json!("quiet"));
    for (revision, fits) in [(7, false), (1, true)] {
        let saved = runtime.perform(ThemeOperation::ProfileSave {
            profile: Box::new(quiet.clone()),
            revision,
        });
        assert_eq!(saved.is_ok(), fits, "{revision}");
    }

    // An edit cannot turn into another profile, and safe mode has no editor.
    let renamed = ThemeOperation::ProfileInspect {
        profile: "work".into(),
        edited: Some(Box::new(quiet)),
    };
    assert!(runtime.perform(renamed).is_err());
}
