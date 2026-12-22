//! FRX-002 rehearsal: preview repository-owned profiles without a registry.
mod common;

use common::default_theme;
use glint_profiles::{HostEnvironment, Layer, ThemeLookup, ThemeProvider, resolve};
use glint_schema::{ProfileErrorCode, ThemeRef, parse_profile};

const CANDIDATE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/profile-fixtures/ferox-offline/profile.json"
));
const EXISTING: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/profile-fixtures/ferox-offline/existing-profile.json"
));
const STANDALONE: &str = r#"{"schemaVersion":1,"id":"default","name":"Default"}"#;

struct NoLookup;
impl ThemeProvider for NoLookup {
    fn lookup(&self, _theme: &ThemeRef) -> ThemeLookup<'_> {
        panic!("standalone and curated profile fixtures must not resolve an external theme")
    }
}

#[test]
fn curated_profile_is_only_a_separate_preview_input() {
    let standalone = parse_profile(STANDALONE).unwrap();
    let existing = parse_profile(EXISTING).unwrap();
    let candidate = parse_profile(CANDIDATE).unwrap();
    let default = default_theme();
    let host = HostEnvironment::new();
    let clean = resolve(&standalone, &NoLookup, &default, &host);
    let prior = resolve(&existing, &NoLookup, &default, &host);

    let preview = resolve(&candidate, &NoLookup, &default, &host);
    assert_eq!(preview.profile, "ferox-offline-fixture");
    let mut expected_tokens = clean.tokens.clone();
    let expected_radius = expected_tokens.get_mut("radius.md").unwrap();
    expected_radius.value = "12px".into();
    expected_radius.layer = Layer::User;
    expected_radius.theme = None;
    assert_eq!(preview.tokens, expected_tokens);
    assert!(preview.diagnostics.is_empty(), "{:?}", preview.diagnostics);
    assert_eq!(preview.color_scheme, clean.color_scheme);
    assert_eq!(preview.surfaces, clean.surfaces);
    assert_eq!(preview.wallpaper, clean.wallpaper);
    assert_eq!(clean.tokens["radius.md"].value, "8px");
    assert_eq!(prior.tokens["radius.md"].value, "24px");
    assert_eq!(resolve(&standalone, &NoLookup, &default, &host), clean);
    assert_eq!(resolve(&existing, &NoLookup, &default, &host), prior);
}

#[test]
#[should_panic(
    expected = "standalone and curated profile fixtures must not resolve an external theme"
)]
fn lookup_guard_rejects_a_profile_that_references_a_base_theme() {
    // Positive control: an actual resolver lookup reaches the no-network guard.
    let profile = parse_profile(
        r#"{
            "schemaVersion": 1,
            "id": "lookup-control",
            "name": "Lookup control",
            "baseTheme": {"id": "dev.example.lookup", "version": "1.0.0"}
        }"#,
    )
    .unwrap();
    let _plan = resolve(
        &profile,
        &NoLookup,
        &default_theme(),
        &HostEnvironment::new(),
    );
}

#[test]
fn a_future_profile_revision_is_not_migrated_or_previewed() {
    let mut value: serde_json::Value = serde_json::from_str(CANDIDATE).unwrap();
    value["schemaVersion"] = serde_json::json!(2);
    let error = parse_profile(&value.to_string()).unwrap_err();
    assert_eq!(error.code(), ProfileErrorCode::UnsupportedSchemaVersion);
    assert_eq!(error.pointer(), "/schemaVersion");
}
