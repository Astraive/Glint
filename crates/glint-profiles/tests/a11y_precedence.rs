//! A11Y-004: what the user asked the system for wins over every theme and every
//! profile, checked for the default theme and the sample themes of the repository:
//! `cargo test -p glint-profiles --test a11y_precedence`.
//!
//! Real pages follow the same rules in `apps/cli/tests/browser/preview.mjs` and
//! `crates/glint-windows/tests/accessibility.rs`.

mod common;

use std::fs;

use common::*;
use glint_profiles::{HostEnvironment, Layer, ResolvedPlan, ThemeSet, resolve};
use glint_schema::{
    Accessibility, CONTRAST_REQUIREMENTS, ColorScheme, MAX_TEXT_PERCENT, Rgba, TOKEN_REGISTRY,
    TokenFile, TokenKind, contrast_ratio, parse_tokens,
};
use serde_json::json;

/// What `glint theme create` gives to new themes is the default theme's file.
fn themes() -> Vec<(String, TokenFile)> {
    let mut found = Vec::new();
    for folder in ["themes", "examples"] {
        let Ok(entries) = fs::read_dir(repo_path(folder)) else {
            continue;
        };
        for entry in entries {
            let file = entry.unwrap().path().join("theme/tokens.json");
            if file.is_file() {
                let tokens = parse_tokens(&read(&file)).unwrap();
                found.push((file.display().to_string(), tokens));
            }
        }
    }
    assert!(!found.is_empty());
    found
}

/// The default theme shown with `tokens`, and a user who wants the opposite of what
/// they asked the system for.
fn plan(tokens: &TokenFile, scheme: ColorScheme, needs: Accessibility) -> ResolvedPlan {
    let profile = profile(json!({
        "schemaVersion": 1, "id": "mine", "name": "Mine",
        "tokenOverrides": { "motion.duration.fast": "2s", "font.size.base": "9px" },
    }));
    let mut theme = default_theme();
    theme.tokens = Some(tokens.clone());
    let host = HostEnvironment::new()
        .with_color_scheme(scheme)
        .with_accessibility(needs);
    resolve(&profile, &ThemeSet::new(), &theme, &host)
}

fn color(plan: &ResolvedPlan, name: &str) -> Rgba {
    Rgba::parse_hex(&plan.tokens[name].value).unwrap()
}

fn pixels(value: &str) -> f64 {
    value.strip_suffix("px").unwrap().parse().unwrap()
}

#[test]
fn every_theme_gives_way_to_each_setting() {
    for (name, tokens) in themes() {
        for scheme in tokens.colors.keys().copied() {
            let as_wanted = plan(&tokens, scheme, Accessibility::default());
            assert!(
                as_wanted
                    .tokens
                    .values()
                    .all(|token| token.layer != Layer::HostRestriction)
            );
            assert_eq!(as_wanted.tokens["motion.duration.fast"].value, "2s");

            let still = plan(
                &tokens,
                scheme,
                Accessibility {
                    reduced_motion: true,
                    ..Accessibility::default()
                },
            );
            for spec in TOKEN_REGISTRY
                .iter()
                .filter(|s| s.kind == TokenKind::Duration)
            {
                let token = &still.tokens[spec.name];
                assert_eq!(token.value, "0ms", "{} in {name}", spec.name);
                assert_eq!(token.layer, Layer::HostRestriction);
            }
            assert_eq!(
                still.tokens["font.size.base"],
                as_wanted.tokens["font.size.base"]
            );

            let clear = plan(
                &tokens,
                scheme,
                Accessibility {
                    more_contrast: true,
                    ..Accessibility::default()
                },
            );
            for pair in CONTRAST_REQUIREMENTS {
                let behind = color(&clear, pair.background);
                let ratio = contrast_ratio(color(&clear, pair.foreground), behind);
                // Nothing on a button of a middling colour can be clearer than this.
                let most = ["#000000", "#ffffff"]
                    .map(|text| contrast_ratio(Rgba::parse_hex(text).unwrap(), behind))
                    .into_iter()
                    .fold(0.0, f64::max);
                let needed = if pair.minimum < 4.5 {
                    4.5
                } else {
                    7.0_f64.min(most)
                };
                assert!(
                    ratio >= needed,
                    "{} on {} is {ratio:.2}:1 in {name}, {}",
                    pair.foreground,
                    pair.background,
                    scheme.as_str()
                );
            }
            assert_eq!(
                clear.tokens["border.subtle"].value,
                clear.tokens["text.primary"].value
            );

            let large = plan(
                &tokens,
                scheme,
                Accessibility {
                    text_percent: 200,
                    ..Accessibility::default()
                },
            );
            for size in ["font.size.small", "font.size.base", "font.size.large"] {
                assert_eq!(
                    pixels(&large.tokens[size].value),
                    2.0 * pixels(&as_wanted.tokens[size].value),
                    "{size} in {name}"
                );
            }
            // An engine that makes the whole page larger does the same by itself.
            let zoomed = plan(
                &tokens,
                scheme,
                Accessibility {
                    text_percent: 200,
                    engine_zooms: true,
                    ..Accessibility::default()
                },
            );
            assert_eq!(zoomed.tokens, as_wanted.tokens);
        }
        println!("{name}: checked");
    }
}

#[test]
fn a_user_is_told_which_of_their_values_does_not_count() {
    let (_, tokens) = themes().remove(0);
    let needs = Accessibility {
        reduced_motion: true,
        more_contrast: true,
        text_percent: MAX_TEXT_PERCENT + 1,
        engine_zooms: false,
    };
    let plan = plan(&tokens, ColorScheme::Dark, needs);
    let told: Vec<&str> = plan
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.pointer.as_str())
        .collect();
    assert_eq!(
        told,
        [
            "/tokenOverrides/font.size.base",
            "/tokenOverrides/motion.duration.fast"
        ]
    );
    assert_eq!(plan.tokens["font.size.base"].value, "27px", "300 % at most");
}

/// Colours that no theme can have, because the checks of a package refuse them, and
/// one that has enough contrast already.
#[test]
fn a_color_changes_only_when_it_falls_short() {
    let needs = Accessibility {
        more_contrast: true,
        ..Accessibility::default()
    };
    let changed = needs.restrict(|name| match name {
        "background.default" => Some("#777777"),
        "text.primary" => Some("#808080"),
        "accent.default" => Some("#ffffff"),
        "text.on-accent" => Some("#111111"),
        _ => None,
    });
    assert_eq!(
        changed["text.primary"], "#000000",
        "4.69:1, white has 4.48:1"
    );
    assert!(!changed.contains_key("text.on-accent"));
}
