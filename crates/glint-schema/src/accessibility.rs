//! What the user asked the system for, so that they can see and use a desktop
//! (A11Y-004). It wins over every value of a theme or a profile.

use std::collections::BTreeMap;

use crate::tokens::{
    CONTRAST_REQUIREMENTS, Rgba, TOKEN_REGISTRY, TokenKind, contrast_ratio, css_variable_name,
};
use crate::{ColorScheme, TokenFile};

/// The largest text size, in percent. Windows offers up to 225.
pub const MAX_TEXT_PERCENT: u16 = 300;

/// Ends every animation and transition of a page at once, also one that a theme
/// did not make with its motion tokens. An animation still reaches its end, because a
/// theme can need how it ends; a transition has none, or every change of a style
/// would be one that starts from the old value.
const STILL: &str = "*, ::before, ::after { animation-duration: 0.01ms !important; \
    animation-delay: 0s !important; animation-iteration-count: 1 !important; \
    transition-duration: 0s !important; transition-delay: 0s !important; \
    scroll-behavior: auto !important; }";

/// The accessibility settings of the system that change how a theme looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accessibility {
    /// Less motion: every `motion.duration.*` is `0ms`.
    pub reduced_motion: bool,
    /// More contrast: text that has to have 4.5:1 gets 7:1, and what has to have
    /// 3:1 gets 4.5:1. A colour that falls short becomes black or white, which is the
    /// most there can be on a coloured button.
    pub more_contrast: bool,
    /// How large text is, in percent, from 100 to [`MAX_TEXT_PERCENT`]. `font.size.*`
    /// grows, and the windows of the surfaces with it.
    pub text_percent: u16,
    /// The engine that shows the pages makes them larger as a whole by itself, so only
    /// their windows have to grow.
    pub engine_zooms: bool,
}

impl Default for Accessibility {
    fn default() -> Self {
        Self {
            reduced_motion: false,
            more_contrast: false,
            text_percent: 100,
            engine_zooms: false,
        }
    }
}

impl Accessibility {
    /// A length of a surface's window, in logical pixels, with room for the text.
    pub fn room(&self, length: u32) -> u32 {
        let percent = u32::from(self.text_percent.clamp(100, MAX_TEXT_PERCENT));
        length.saturating_mul(percent) / 100
    }

    /// The tokens whose value has to be another one, given the values that a theme
    /// and a profile chose.
    pub fn restrict<'a>(
        &self,
        value: impl Fn(&str) -> Option<&'a str>,
    ) -> BTreeMap<&'static str, String> {
        let mut changed = BTreeMap::new();
        if self.reduced_motion {
            changed.extend(names(TokenKind::Duration).map(|name| (name, "0ms".to_owned())));
        }
        let percent = self.text_percent.clamp(100, MAX_TEXT_PERCENT);
        if percent > 100 && !self.engine_zooms {
            for name in names(TokenKind::Dimension).filter(|name| name.starts_with("font.size.")) {
                if let Some(larger) = value(name).and_then(|size| scaled(size, percent)) {
                    changed.insert(name, larger);
                }
            }
        }
        if self.more_contrast {
            changed.extend(clearer(value));
        }
        changed
    }

    /// The style sheet that makes a page of a theme follow these settings. Its rules are
    /// in a layer, where `!important` beats an `!important` outside one, however exact
    /// the selector there is. Empty when there is nothing to change.
    pub fn css(&self, tokens: &TokenFile, scheme: ColorScheme) -> String {
        let changed = self.restrict(|name| tokens.value(scheme, name));
        if changed.is_empty() && !self.reduced_motion {
            return String::new();
        }
        let mut css = "@layer glint { ".to_owned();
        if !changed.is_empty() {
            css.push_str(":root { ");
            if self.more_contrast {
                // The colours belong to this scheme, so all of them are said again.
                css.push_str(&format!("color-scheme: {} !important; ", scheme.as_str()));
                for name in names(TokenKind::Color).filter(|name| !changed.contains_key(name)) {
                    if let Some(value) = tokens.value(scheme, name) {
                        push(&mut css, name, value);
                    }
                }
            }
            for (name, value) in &changed {
                push(&mut css, name, value);
            }
            css.push('}');
        }
        if self.reduced_motion {
            css.push(' ');
            css.push_str(STILL);
        }
        css.push_str(" }");
        css
    }
}

fn push(css: &mut String, name: &str, value: &str) {
    css.push_str(&format!(
        "{}: {value} !important; ",
        css_variable_name(name)
    ));
}

fn names(kind: TokenKind) -> impl Iterator<Item = &'static str> {
    TOKEN_REGISTRY
        .iter()
        .filter(move |spec| spec.kind == kind)
        .map(|spec| spec.name)
}

/// `13px` at 150 % is `19.5px`.
fn scaled(size: &str, percent: u16) -> Option<String> {
    let unit = size.find(|c: char| c.is_ascii_alphabetic())?;
    let number: f64 = size[..unit].parse().ok()?;
    let larger = (number * f64::from(percent)).round() / 100.0;
    Some(format!("{larger}{}", &size[unit..]))
}

/// Colours for text, for the focus ring and for borders that can be told apart
/// from what is behind them.
fn clearer<'a>(value: impl Fn(&str) -> Option<&'a str>) -> BTreeMap<&'static str, String> {
    let color = |name: &str| value(name).and_then(Rgba::parse_hex);
    // For each colour in front, everything it can be on and the ratio it needs.
    let mut pairs: BTreeMap<&'static str, (f64, Vec<Rgba>)> = BTreeMap::new();
    for requirement in CONTRAST_REQUIREMENTS {
        if let Some(behind) = color(requirement.background) {
            let (needed, all) = pairs.entry(requirement.foreground).or_default();
            *needed = if requirement.minimum < 4.5 { 4.5 } else { 7.0 };
            all.push(behind);
        }
    }
    let mut changed = BTreeMap::new();
    for (name, (needed, behind)) in pairs {
        let Some(front) = color(name) else { continue };
        let worst = |front: Rgba| {
            behind
                .iter()
                .map(|behind| contrast_ratio(front, *behind))
                .fold(f64::INFINITY, f64::min)
        };
        let now = worst(front);
        if now >= needed {
            continue;
        }
        let gray = |level: u8| Rgba {
            r: level,
            g: level,
            b: level,
            a: 255,
        };
        // On one colour, one of the two has more contrast than anything else.
        let (white, black) = (worst(gray(255)), worst(gray(0)));
        if white.max(black) > now {
            let clearest = if white >= black { "#ffffff" } else { "#000000" };
            changed.insert(name, clearest.to_owned());
        }
    }
    // A border says where a control ends, so it is as clear as the text in it.
    if let Some(text) = changed
        .get("text.primary")
        .cloned()
        .or_else(|| value("text.primary").map(str::to_owned))
    {
        for name in names(TokenKind::Color).filter(|name| name.starts_with("border.")) {
            changed.insert(name, text.clone());
        }
    }
    changed
}
