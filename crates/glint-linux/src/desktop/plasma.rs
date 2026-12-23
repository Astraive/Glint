//! KDE Plasma's colour scheme and global theme (LNX-008), through the tools
//! that Plasma ships for it. Only a scheme or theme that is installed can be
//! chosen. The desktop's layout is never reset, and KWin only gets what a
//! global theme itself brings.

use std::collections::BTreeMap;

use glint_installer::{NativeAdapter, NativeError, RestoreSemantics};
use serde::{Deserialize, Serialize};

use super::{check_name, failure, native_error, unknown_intent};
use glint_system::tool::Tool;

use crate::environment::Environment;

/// ID of the adapter.
pub const PLASMA_ADAPTER: &str = "linux.plasma";
/// Setting: the name of an installed colour scheme.
pub const KDE_COLOR_SCHEME: &str = "kdeColorScheme";
/// Setting: the ID of an installed global theme.
pub const KDE_GLOBAL_THEME: &str = "kdeGlobalTheme";

/// What a global theme changes: name, file, group, key.
const PARTS: [(&str, &str, &str, &str); 7] = [
    ("colour scheme", "kdeglobals", "General", "ColorScheme"),
    ("application style", "kdeglobals", "KDE", "widgetStyle"),
    ("icons", "kdeglobals", "Icons", "Theme"),
    ("cursor", "kcminputrc", "Mouse", "cursorTheme"),
    ("Plasma style", "plasmarc", "Theme", "name"),
    ("splash screen", "ksplashrc", "KSplash", "Theme"),
    (
        "window decoration",
        "kwinrc",
        "org.kde.kdecoration2",
        "theme",
    ),
];

/// A global theme and what the user had chosen beside it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Appearance {
    theme: String,
    parts: BTreeMap<String, String>,
}

/// The adapter for Plasma's appearance.
pub struct PlasmaAdapter {
    colors: Tool,
    themes: Tool,
    cursors: Tool,
    styles: Tool,
    read: [Tool; 2],
}

impl PlasmaAdapter {
    /// An adapter for the session of `environment`.
    pub fn new(environment: &Environment) -> Self {
        let tool = |name: &str| environment.tool(name);
        Self {
            colors: tool("plasma-apply-colorscheme"),
            themes: tool("plasma-apply-lookandfeel"),
            cursors: tool("plasma-apply-cursortheme"),
            styles: tool("plasma-apply-desktoptheme"),
            read: [tool("kreadconfig6"), tool("kreadconfig5")],
        }
    }

    pub(super) fn probe(&self) -> Result<(), NativeError> {
        self.schemes().map(drop)
    }

    fn run(tool: &Tool, args: &[&str]) -> Result<String, NativeError> {
        tool.run(args).map_err(|error| native_error(&error))
    }

    /// The installed colour schemes, and the current one.
    fn schemes(&self) -> Result<(Vec<String>, Option<String>), NativeError> {
        let list = Self::run(&self.colors, &["--list-schemes"])?;
        let (mut schemes, mut current) = (Vec::new(), None);
        for line in list.lines() {
            let Some(name) = line.trim().strip_prefix("* ") else {
                continue;
            };
            // "(current color scheme)", in brackets in any version.
            let (name, is_current) = match name.rsplit_once(" (") {
                Some((name, note)) if note.contains("current") => (name, true),
                _ => (name, false),
            };
            if is_current {
                current = Some(name.to_owned());
            }
            schemes.push(name.to_owned());
        }
        Ok((schemes, current))
    }

    fn set_colors(&self, name: &str) -> Result<(), NativeError> {
        let name = check_name("colour scheme", name)?;
        let (schemes, current) = self.schemes()?;
        if !schemes.iter().any(|known| known == name) {
            return Err(failure(format!(
                "the colour scheme {name} is not installed"
            )));
        }
        if current.as_deref() == Some(name) {
            return Ok(());
        }
        Self::run(&self.colors, &[name])?;
        let (_, now) = self.schemes()?;
        if now.as_deref() == Some(name) {
            Ok(())
        } else {
            Err(failure(format!(
                "Plasma kept the colour scheme {}",
                now.unwrap_or_default()
            )))
        }
    }

    /// One value of Plasma's configuration; empty when it is not set.
    fn config(&self, file: &str, group: &str, key: &str) -> Result<String, NativeError> {
        let args = ["--file", file, "--group", group, "--key", key];
        let value = self.read[0]
            .run(&args)
            .or_else(|_| self.read[1].run(&args))
            .map_err(|error| native_error(&error))?;
        Ok(value.trim().to_owned())
    }

    fn appearance(&self) -> Result<Appearance, NativeError> {
        let parts = PARTS
            .iter()
            .map(|(name, file, group, key)| {
                Ok(((*name).to_owned(), self.config(file, group, key)?))
            })
            .collect::<Result<_, NativeError>>()?;
        Ok(Appearance {
            theme: self.config("kdeglobals", "KDE", "LookAndFeelPackage")?,
            parts,
        })
    }

    fn set_theme(&self, id: &str) -> Result<(), NativeError> {
        let id = check_name("global theme", id)?;
        let list = Self::run(&self.themes, &["--list"])?;
        if !list.lines().any(|known| known.trim() == id) {
            return Err(failure(format!("the global theme {id} is not installed")));
        }
        // Without --resetLayout: panels and widgets stay the user's.
        Self::run(&self.themes, &["--apply", id])?;
        let now = self.config("kdeglobals", "KDE", "LookAndFeelPackage")?;
        if now == id {
            Ok(())
        } else {
            Err(failure(format!("Plasma kept the global theme {now}")))
        }
    }

    /// Brings back the theme, then what the user had chosen beside it, and
    /// names the parts for which that did not work.
    fn restore_theme(&self, before: &Appearance) -> Result<(), NativeError> {
        self.set_theme(&before.theme)?;
        let part = |name: &str| {
            before
                .parts
                .get(name)
                .filter(|value| !value.is_empty())
                .and_then(|value| check_name("part", value).ok())
        };
        if let Some(name) = part("colour scheme") {
            self.set_colors(name)?;
        }
        for (name, tool) in [("cursor", &self.cursors), ("Plasma style", &self.styles)] {
            if let Some(value) = part(name) {
                Self::run(tool, &[value])?;
            }
        }
        let now = self.appearance()?;
        let left: Vec<&str> = before
            .parts
            .iter()
            .filter(|(name, value)| !value.is_empty() && now.parts.get(*name) != Some(*value))
            .map(|(name, _)| name.as_str())
            .collect();
        if left.is_empty() {
            Ok(())
        } else {
            Err(failure(format!(
                "the global theme {} is back, but not your own choice of {}",
                before.theme,
                left.join(", ")
            )))
        }
    }
}

impl NativeAdapter for PlasmaAdapter {
    fn id(&self) -> &str {
        PLASMA_ADAPTER
    }

    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::REVERSIBLE
    }

    fn snapshot(&mut self, setting: &str) -> Result<String, NativeError> {
        match setting {
            KDE_COLOR_SCHEME => self
                .schemes()?
                .1
                .ok_or_else(|| failure("Plasma does not name its current colour scheme")),
            KDE_GLOBAL_THEME => {
                let appearance = self.appearance()?;
                if appearance.theme.is_empty() {
                    return Err(failure("Plasma does not name its current global theme"));
                }
                serde_json::to_string(&appearance).map_err(|error| failure(error.to_string()))
            }
            _ => Err(unknown_intent(PLASMA_ADAPTER, setting)),
        }
    }

    fn apply(&mut self, setting: &str, value: &str) -> Result<(), NativeError> {
        match setting {
            KDE_COLOR_SCHEME => self.set_colors(value),
            KDE_GLOBAL_THEME => self.set_theme(value),
            _ => Err(unknown_intent(PLASMA_ADAPTER, setting)),
        }
    }

    fn restore(&mut self, setting: &str, snapshot: &str) -> Result<(), NativeError> {
        match setting {
            KDE_COLOR_SCHEME => self.set_colors(snapshot),
            KDE_GLOBAL_THEME => {
                let before =
                    serde_json::from_str(snapshot).map_err(|error| failure(error.to_string()))?;
                self.restore_theme(&before)
            }
            _ => Err(unknown_intent(PLASMA_ADAPTER, setting)),
        }
    }
}
