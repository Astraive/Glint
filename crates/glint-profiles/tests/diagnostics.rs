//! Per-surface resolution diagnostics (PRF-003): a mixed profile reports the
//! documented fields for every surface, as JSON and as text.
//!
//! Run with `cargo test -p glint-profiles --test diagnostics`.

mod common;

use common::*;
use glint_profiles::{
    HostEnvironment, HostFacts, SurfaceReport, ThemeInput, ThemeSet, inspect, resolve,
};
use glint_schema::{PackageRelease, Profile};
use serde_json::{Value, json};

/// A Windows-like host that shows docks and panels and grants the dock theme
/// its audio permission.
struct Host;

impl HostFacts for Host {
    fn host(&self, capability: &str) -> String {
        match capability {
            "surface.dock" | "surface.panel" => "windows.appbar".to_owned(),
            _ => "windows".to_owned(),
        }
    }

    fn capability(&self, capability: &str) -> String {
        match capability {
            "surface.notification" => "unsupported-platform".to_owned(),
            _ => "supported".to_owned(),
        }
    }

    fn is_granted(&self, release: &PackageRelease, capability: &str) -> bool {
        release.key.id() == "dev.example.glassdock" && capability == "system.audio.read"
    }
}

/// `glassdock` that also declares audio (required) and media (optional).
fn audio_dock() -> ThemeInput {
    let mut theme = glassdock();
    theme.manifest.required_capabilities = vec!["surface.dock".into(), "system.audio.read".into()];
    theme.manifest.optional_capabilities = vec!["system.media.read".into()];
    theme
}

fn mixed() -> Profile {
    profile(json!({
        "schemaVersion": 1,
        "id": "profile.custom-mix",
        "name": "Custom Mix",
        "baseTheme": { "id": "dev.example.mono", "version": "1.0.0" },
        "surfaces": {
            "dock": { "theme": "dev.example.glassdock", "version": "1.1.0" },
            "notification": { "theme": "dev.example.notifs", "version": "0.4.0" }
        }
    }))
}

fn host() -> HostEnvironment {
    HostEnvironment::new().with_unusable_capability("surface.notification")
}

fn report(themes: &ThemeSet, surface: &str) -> SurfaceReport {
    let profile = mixed();
    let plan = resolve(&profile, themes, &default_theme(), &host());
    inspect(&profile, &plan, &Host)
        .into_iter()
        .find(|report| report.surface == surface)
        .unwrap_or_else(|| panic!("no report for {surface}"))
}

#[test]
fn a_mixed_profile_reports_the_documented_fields() {
    let themes = ThemeSet::new()
        .with(mono())
        .with(audio_dock())
        .with(notifs());
    let profile = mixed();
    let plan = resolve(&profile, &themes, &default_theme(), &host());
    let reports: Vec<Value> = inspect(&profile, &plan, &Host)
        .iter()
        .map(SurfaceReport::to_json)
        .collect();
    assert_eq!(
        Value::Array(reports),
        json!([
            {
                "surface": "dock",
                "source": "dev.example.mono@1.0.0",
                "override": "dev.example.glassdock@1.1.0",
                "host": "windows.appbar",
                "capability": "supported",
                "permissions": [
                    { "id": "system.audio.read", "granted": true },
                    { "id": "system.media.read", "granted": false }
                ],
                "fallback": null
            },
            {
                "surface": "notification",
                "source": null,
                "override": "dev.example.notifs@0.4.0",
                "host": "windows",
                "capability": "unsupported-platform",
                "permissions": [],
                "fallback": null
            },
            {
                "surface": "panel",
                "source": "dev.example.mono@1.0.0",
                "override": null,
                "host": "windows.appbar",
                "capability": "supported",
                "permissions": [],
                "fallback": null
            }
        ])
    );
}

/// The example of "Resolution diagnostics" in the plan, field for field
/// (package IDs use the dotted form of ADR 0006).
#[test]
fn the_text_form_matches_the_documented_example() {
    let mut dock = audio_dock();
    dock.manifest.optional_capabilities.clear();
    let themes = ThemeSet::new().with(mono()).with(dock).with(notifs());
    assert_eq!(
        report(&themes, "dock").to_string(),
        "source: dev.example.mono@1.0.0\n\
         override: dev.example.glassdock@1.1.0\n\
         host: windows.appbar\n\
         capability: supported\n\
         permissions: system.audio.read\n\
         fallback: none"
    );
}

#[test]
fn a_fallback_names_what_failed_why_and_what_is_used_instead() {
    let themes = ThemeSet::new().with(mono()).with(notifs());
    let dock = report(&themes, "dock");
    assert_eq!(
        dock.to_json()["fallback"],
        json!({
            "from": "dev.example.glassdock@1.1.0",
            "reason": "missing",
            "to": "dev.example.mono@1.0.0"
        })
    );
    assert_eq!(dock.source.as_deref(), Some("dev.example.mono@1.0.0"));
    assert!(
        dock.to_string().ends_with(
            "fallback: dev.example.mono@1.0.0 (dev.example.glassdock@1.1.0 is unusable: missing)"
        ),
        "{dock}"
    );
}

#[test]
fn a_surface_no_layer_provides_is_reported_as_not_shown() {
    let themes = ThemeSet::new().with(mono()).with(audio_dock());
    let notification = report(&themes, "notification").to_json();
    assert_eq!(notification["source"], Value::Null);
    assert_eq!(notification["override"], "dev.example.notifs@0.4.0");
    assert_eq!(
        notification["fallback"],
        json!({
            "from": "dev.example.notifs@0.4.0",
            "reason": "unavailable",
            "to": null
        })
    );
}
