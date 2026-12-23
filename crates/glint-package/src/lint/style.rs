//! CSS: contrast that can be read off a rule, motion, and the focus ring.

use glint_schema::{Rgba, TokenFile, contrast_ratio};

use super::{Finding, FindingLevel, Report, token_color};

/// WCAG AA for text of ordinary size.
const MIN_CONTRAST: f64 = 4.5;

/// Whether anything of the theme moves, and whether it asks if it may.
#[derive(Default)]
pub(super) struct Motion {
    pub(super) respected: bool,
    pub(super) first: Option<(String, usize)>,
}

impl Motion {
    pub(super) fn note(&mut self, report: &Report<'_>, at: usize) {
        if self.first.is_none() {
            let line = report.text[..at].matches('\n').count() + 1;
            self.first = Some((report.file.to_owned(), line));
        }
    }

    pub(super) fn finding(self) -> Option<Finding> {
        let (file, line) = self.first.filter(|_| !self.respected)?;
        Some(Finding {
            level: FindingLevel::Warning,
            code: "GLINT_A11Y_MOTION",
            file,
            line,
            message: "something moves here, and nothing turns it off for people who ask for less \
                      motion; use the motion.duration tokens, or @media (prefers-reduced-motion)"
                .into(),
        })
    }
}

/// `text` without comments and strings, offsets kept.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let skipped = if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            rest[1..].find(quote).map_or(rest.len(), |end| end + 2)
        } else {
            0
        };
        if skipped == 0 {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            rest = &rest[c.len_utf8()..];
        } else {
            out.extend(
                rest[..skipped]
                    .bytes()
                    .map(|b| if b == b'\n' { '\n' } else { ' ' }),
            );
            rest = &rest[skipped..];
        }
    }
    out
}

pub(super) fn lint(report: &mut Report<'_>, tokens: Option<&TokenFile>, motion: &mut Motion) {
    let css = plain(report.text);
    if css.contains("prefers-reduced-motion") {
        motion.respected = true;
    }
    let shows_focus = css.contains(":focus-visible") || css.contains(":focus");
    // The innermost blocks are the rules; what is around them does not matter.
    let mut start = 0;
    while let Some(open) = css[start..].find('{').map(|at| start + at) {
        let Some(end) = css[open + 1..].find(['{', '}']).map(|at| open + 1 + at) else {
            break;
        };
        if css.as_bytes()[end] == b'}' {
            rule(report, &css, open + 1, end, tokens, motion, shows_focus);
        }
        start = if css.as_bytes()[end] == b'}' {
            end + 1
        } else {
            end
        };
        // A nested rule starts right after its declarations.
        if start == end {
            rule(report, &css, open + 1, end, tokens, motion, shows_focus);
        }
    }
}

fn rule(
    report: &mut Report<'_>,
    css: &str,
    from: usize,
    to: usize,
    tokens: Option<&TokenFile>,
    motion: &mut Motion,
    shows_focus: bool,
) {
    let mut color = None;
    let mut background = None;
    let mut at = from;
    for declaration in css[from..to].split(';') {
        let place = at + (declaration.len() - declaration.trim_start().len());
        at += declaration.len() + 1;
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "color" => color = parse_color(value, tokens).map(|parsed| (place, parsed)),
            "background" | "background-color" => background = parse_color(value, tokens),
            "animation" | "animation-name" | "transition"
                if !matches!(value, "none" | "inherit" | "initial")
                    && !value.contains("--glint-motion-duration-") =>
            {
                motion.note(report, place);
            }
            "outline" | "outline-width"
                if matches!(value, "none" | "0" | "0px") && !shows_focus =>
            {
                report.warn(
                    "GLINT_A11Y_FOCUS",
                    place,
                    "this hides where the keyboard is; style :focus-visible instead",
                );
            }
            _ => {}
        }
    }
    if let (Some((place, color)), Some(background)) = (color, background) {
        let ratio = contrast_ratio(color, background);
        if ratio < MIN_CONTRAST {
            report.warn(
                "GLINT_A11Y_CONTRAST",
                place,
                format!(
                    "this text has a contrast of {ratio:.1} to 1 with its background; \
                     {MIN_CONTRAST} is the least that is easy to read"
                ),
            );
        }
    }
}

/// A color that is certain here: a hex value or a token. Transparent ones depend
/// on what is behind them.
fn parse_color(value: &str, tokens: Option<&TokenFile>) -> Option<Rgba> {
    let value = value.trim_end_matches("!important").trim();
    let variable = value
        .strip_prefix("var(")
        .and_then(|rest| rest.strip_suffix(')'));
    let text = match variable {
        Some(variable) => token_color(tokens?, variable.split(',').next()?.trim())?,
        None if value.eq_ignore_ascii_case("white") => "#fff".to_owned(),
        None if value.eq_ignore_ascii_case("black") => "#000".to_owned(),
        None => value.to_owned(),
    };
    Rgba::parse_hex(&text).filter(|color| color.a == 255)
}
