//! The status colours of the token contract (THM-007, ADR 0019): optional, with
//! the theme's own accent and text as stand-ins, held to the same contrast, and
//! in the default theme told apart without a hue.

use std::path::Path;

use glint_schema::{
    CONTRAST_REQUIREMENTS, ColorScheme, Rgba, TOKEN_REGISTRY, TokenErrorCode, TokenFile,
    contrast_ratio, fallback_token, parse_tokens, validate_tokens,
};
use serde_json::{Value, json};

const STATES: [&str; 4] = ["success", "warning", "danger", "info"];

fn default_doc() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/default/theme/tokens.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The document of a theme made before status colours existed.
fn old_doc() -> Value {
    let mut doc = default_doc();
    for scheme in ["dark", "light"] {
        doc["colorSchemes"][scheme]
            .as_object_mut()
            .unwrap()
            .retain(|name, _| !name.starts_with("status."));
    }
    doc
}

fn parsed(doc: &Value) -> TokenFile {
    parse_tokens(&doc.to_string()).unwrap()
}

#[test]
fn a_theme_with_and_without_status_colours_validates() {
    let with = parsed(&default_doc());
    let without = parsed(&old_doc());
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        for state in STATES {
            let value = |file: &TokenFile, leaf: &str| {
                file.value(scheme, &format!("status.{state}.{leaf}"))
                    .unwrap_or_else(|| panic!("{state}.{leaf} has a value"))
                    .to_owned()
            };
            // The old theme's own colours stand in, so nothing of another
            // palette appears in it.
            for (leaf, stand_in) in [
                ("fill", "accent.default"),
                ("on-fill", "text.on-accent"),
                ("text", "text.primary"),
            ] {
                assert_eq!(
                    value(&without, leaf),
                    without.value(scheme, stand_in).unwrap()
                );
            }
            assert_ne!(value(&with, "fill"), value(&with, "on-fill"));
        }
    }
    let css = without.to_css();
    assert!(
        css.contains("--glint-status-danger-on-fill: #141518;"),
        "{css}"
    );
}

#[test]
fn only_status_colours_are_optional_and_every_stand_in_is_required() {
    let mut optional = 0;
    for spec in TOKEN_REGISTRY {
        if let Some(stand_in) = fallback_token(spec.name) {
            optional += 1;
            assert!(spec.name.starts_with("status."), "{}", spec.name);
            assert_eq!(fallback_token(stand_in), None, "{stand_in}");
        }
    }
    assert_eq!(optional, 3 * STATES.len());
}

#[test]
fn status_colours_are_held_to_the_contrast_of_text() {
    let mut doc = default_doc();
    doc["colorSchemes"]["dark"]["status.danger.text"] = json!("#5b1a1a");
    doc["colorSchemes"]["light"]["status.info.on-fill"] = json!("#ffffff");
    let problems = validate_tokens(doc.to_string().as_bytes()).unwrap_err();
    let found: Vec<(TokenErrorCode, &str)> = problems
        .iter()
        .map(|problem| (problem.code(), problem.pointer()))
        .collect();
    let dark = (
        TokenErrorCode::LowContrast,
        "/colorSchemes/dark/status.danger.text",
    );
    let light = (
        TokenErrorCode::LowContrast,
        "/colorSchemes/light/status.info.on-fill",
    );
    // Text is checked on each of the four surfaces it can be on.
    assert_eq!(found, [dark, dark, dark, dark, light]);
}

/// The brand has no hue to tell states apart with, and success may not depend
/// on one: fills differ in brightness, and what draws them adds a sign and a
/// word (`themes/default/test/transient.test.mjs`).
#[test]
fn the_default_status_colours_are_neutral_readable_and_differ_without_hue() {
    let tokens = parsed(&default_doc());
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        let colour = |name: &str| Rgba::parse_hex(tokens.value(scheme, name).unwrap()).unwrap();
        for requirement in CONTRAST_REQUIREMENTS {
            let ratio = contrast_ratio(
                colour(requirement.foreground),
                colour(requirement.background),
            );
            assert!(ratio >= requirement.minimum, "{requirement:?}: {ratio:.2}");
        }
        let mut light: Vec<f64> = STATES
            .iter()
            .map(|state| {
                let fill = colour(&format!("status.{state}.fill"));
                let channels = [fill.r, fill.g, fill.b];
                let spread = channels.iter().max().unwrap() - channels.iter().min().unwrap();
                assert!(spread <= 16, "{state} has a hue");
                fill.relative_luminance()
            })
            .collect();
        light.sort_by(f64::total_cmp);
        assert!(
            light
                .windows(2)
                .all(|pair| (pair[1] + 0.05) / (pair[0] + 0.05) > 1.2),
            "{}: {light:?}",
            scheme.as_str()
        );
    }
}
