//! Variants, dependencies and integration intents (SCH-005). What is accepted and
//! refused is in the shared corpus (`tests/package-fixtures/manifests`, run by
//! `tests/fixtures.rs` and by the TypeScript validator); this file checks what
//! the parser makes of it, and the resolution of dependencies.

use std::collections::BTreeMap;
use std::path::Path;

use glint_schema::{
    DependencyCode, DependencyNode, INTEGRATION_KEYS, Platform, VariantName, WarningCode,
    parse_theme_manifest, parse_theme_manifest_with_diagnostics, resolve_dependencies,
};
use serde_json::{Value, json};

fn repo(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap()
}

fn fixture(name: &str) -> String {
    repo(&format!("tests/package-fixtures/manifests/valid/{name}"))
}

#[test]
fn variants_hold_overrides_in_the_order_they_apply() {
    let theme = parse_theme_manifest(&fixture("variants-dependencies-integrations.json")).unwrap();
    let names: Vec<VariantName> = theme.variants.keys().copied().collect();
    assert_eq!(names, VariantName::ALL);

    let light = &theme.variants[&VariantName::Light];
    assert_eq!(light.tokens["accent.default"], "#202228");
    assert_eq!(light.assets["wallpaper"], "assets/light.png");
    let compact = &theme.variants[&VariantName::Compact];
    assert_eq!(compact.placements["panel"]["height"], json!(32));
    assert!(compact.assets.is_empty());

    // The theme asks for the same with and without them.
    assert_eq!(theme.required_capabilities, ["surface.panel"]);
    assert!(theme.optional_capabilities.is_empty());
}

#[test]
fn integrations_are_the_known_settings_and_nothing_else() {
    let theme = parse_theme_manifest(&fixture("variants-dependencies-integrations.json")).unwrap();
    for (system, keys) in INTEGRATION_KEYS {
        let wanted: Vec<&str> = theme.integrations[system]
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(wanted, *keys, "{system:?}");
    }

    // What is unknown is reported and gone, whatever it holds.
    let parsed = parse_theme_manifest_with_diagnostics(&fixture("integrations-unknown.json"));
    let parsed = parsed.unwrap();
    assert_eq!(parsed.warnings.len(), 3);
    assert!(
        parsed
            .warnings
            .iter()
            .all(|warning| warning.code() == WarningCode::UnknownIntegration)
    );
    let left = format!("{:?}", parsed.manifest.integrations);
    assert!(left.contains("gtkColorScheme"));
    for gone in ["postApply", "rm -rf", "beos", "registry", "HKCU"] {
        assert!(!left.contains(gone), "{gone} is still in {left}");
    }
    assert!(parsed.manifest.integrations[&Platform::Windows].is_empty());
}

#[test]
fn json_schema_names_the_same_variants_and_settings() {
    let schema: Value = serde_json::from_str(&repo("schemas/glint-theme-v1.schema.json")).unwrap();
    let names: Vec<&str> = VariantName::ALL.iter().map(|name| name.as_str()).collect();
    let variants = &schema["properties"]["variants"];
    assert_eq!(variants["propertyNames"]["enum"], json!(names));

    let systems = schema["properties"]["integrations"]["properties"]
        .as_object()
        .unwrap();
    assert_eq!(systems.len(), INTEGRATION_KEYS.len());
    for (system, keys) in INTEGRATION_KEYS {
        let known = systems[system.as_str()]["properties"].as_object().unwrap();
        assert!(known.keys().eq(keys.iter()), "{system:?}");
    }
}

// -------------------------------------------------------------- dependencies

fn package(id: &str, version: &str, needs: &[(&str, &str)]) -> DependencyNode {
    DependencyNode {
        id: format!("dev.example.{id}"),
        version: version.parse().unwrap(),
        assets_only: true,
        dependencies: needs
            .iter()
            .map(|(id, range)| (format!("dev.example.{id}"), range.parse().unwrap()))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn theme(needs: &[(&str, &str)]) -> DependencyNode {
    DependencyNode {
        assets_only: false,
        ..package("theme", "1.0.0", needs)
    }
}

#[test]
fn dependencies_resolve_to_the_newest_that_fits_and_come_first() {
    let available = [
        package("icons", "1.0.0", &[]),
        package("icons", "1.4.0", &[("shapes", "^1")]),
        package("icons", "2.0.0", &[]),
        package("shapes", "1.0.1", &[]),
        package("unused", "1.0.0", &[("nowhere", "*")]),
    ];
    let root = theme(&[("icons", ">=1.0.0, <2.0.0"), ("shapes", "*")]);
    let found: Vec<String> = resolve_dependencies(&root, &available)
        .unwrap()
        .iter()
        .map(|package| format!("{} {}", package.id, package.version))
        .collect();
    assert_eq!(
        found,
        ["dev.example.shapes 1.0.1", "dev.example.icons 1.4.0"]
    );
    assert!(
        resolve_dependencies(&theme(&[]), &available)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn dependencies_that_cannot_be_used_say_why() {
    let fail = |root: &DependencyNode, available: &[DependencyNode]| {
        let error = resolve_dependencies(root, available).unwrap_err();
        (error.code, error.path.join(" ").replace("dev.example.", ""))
    };

    let missing = theme(&[("icons", "*")]);
    assert_eq!(
        fail(&missing, &[]),
        (DependencyCode::Missing, "theme icons".into())
    );
    let deep = [package("icons", "1.0.0", &[("shapes", "*")])];
    assert_eq!(
        fail(&missing, &deep),
        (DependencyCode::Missing, "theme icons shapes".into())
    );
    let old = [package("icons", "1.0.0", &[])];
    assert_eq!(
        fail(&theme(&[("icons", "^2")]), &old),
        (DependencyCode::Version, "theme icons".into())
    );

    // Two packages in a circle, and one that comes back to the theme.
    let circle = [
        package("icons", "1.0.0", &[("shapes", "*")]),
        package("shapes", "1.0.0", &[("icons", "*")]),
    ];
    assert_eq!(
        fail(&missing, &circle),
        (DependencyCode::Cycle, "theme icons shapes icons".into())
    );
    let back = [package("icons", "1.0.0", &[("theme", "*")])];
    assert_eq!(
        fail(&missing, &back),
        (DependencyCode::Cycle, "theme icons theme".into())
    );

    // A theme holds code, so nothing can take anything from it.
    let code = [DependencyNode {
        assets_only: false,
        ..package("icons", "1.0.0", &[])
    }];
    assert_eq!(
        fail(&missing, &code),
        (DependencyCode::NotAssets, "theme icons".into())
    );
    let codes: std::collections::BTreeSet<&str> = DependencyCode::ALL
        .iter()
        .map(|code| code.as_str())
        .collect();
    assert_eq!(codes.len(), DependencyCode::ALL.len());
}
