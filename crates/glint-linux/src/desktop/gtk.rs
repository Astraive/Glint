//! The desktop-wide GTK preferences in GSettings (LNX-012):
//! `org.gnome.desktop.interface color-scheme` and `cursor-theme`.

use std::path::PathBuf;

use glint_installer::{NativeAdapter, NativeError, RestoreSemantics};
use glint_platform::{Accessibility, MAX_TEXT_PERCENT};

use super::{check_name, failure, icon_directories, native_error, unknown_intent};
use glint_system::tool::Tool;

use crate::environment::Environment;

/// ID of the adapter.
pub const GTK_ADAPTER: &str = "linux.gtk";
/// Setting: `dark`, `light` or `default`.
pub const GTK_COLOR_SCHEME: &str = "gtkColorScheme";
/// Setting: the name of an installed cursor theme.
pub const CURSOR_THEME: &str = "cursorTheme";

const INTERFACE: &str = "org.gnome.desktop.interface";

/// Reads and writes GSettings through its own tool.
#[derive(Debug, Clone)]
pub(super) struct Settings(Tool);

impl Settings {
    pub(super) fn new(environment: &Environment) -> Self {
        Self(environment.tool("gsettings"))
    }

    /// The value in GVariant text form, as [`set`](Self::set) takes it.
    pub(super) fn get(&self, schema: &str, key: &str) -> Result<String, NativeError> {
        self.0
            .run(&["get", schema, key])
            .map(|value| value.trim().to_owned())
            .map_err(|error| native_error(&error))
    }

    /// Whether this version of the schema has `key`.
    pub(super) fn has(&self, schema: &str, key: &str) -> Result<bool, NativeError> {
        self.0
            .run(&["list-keys", schema])
            .map(|keys| keys.lines().any(|known| known.trim() == key))
            .map_err(|error| native_error(&error))
    }

    /// Sets a value and reads it back: without a settings service the tool
    /// succeeds and forgets it.
    pub(super) fn set(&self, schema: &str, key: &str, value: &str) -> Result<(), NativeError> {
        self.0
            .run(&["set", schema, key, value])
            .map_err(|error| native_error(&error))?;
        let now = self.get(schema, key)?;
        if now == value {
            Ok(())
        } else {
            Err(failure(format!("{schema} {key} stayed {now}")))
        }
    }
}

/// What the user set for the whole desktop under Accessibility (A11Y-004). GNOME
/// keeps it here, and other desktops write the first one for GTK applications.
pub(crate) fn accessibility(environment: &Environment) -> Accessibility {
    let settings = Settings::new(environment);
    let read = |schema, key| settings.get(schema, key).ok();
    let factor = read(INTERFACE, "text-scaling-factor").and_then(|text| text.parse::<f64>().ok());
    Accessibility {
        reduced_motion: read(INTERFACE, "enable-animations").as_deref() == Some("false"),
        more_contrast: read("org.gnome.desktop.a11y.interface", "high-contrast").as_deref()
            == Some("true"),
        // Smaller text is a matter of taste, which a theme may have its own of.
        text_percent: factor.map_or(100, |factor| {
            (factor * 100.0)
                .round()
                .clamp(100.0, f64::from(MAX_TEXT_PERCENT)) as u16
        }),
        engine_zooms: false,
    }
}

/// `text` as a GVariant string.
pub(super) fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The adapter for the GTK preferences.
pub struct GtkAdapter {
    settings: Settings,
    icons: Vec<PathBuf>,
}

impl GtkAdapter {
    /// An adapter for the session of `environment`.
    pub fn new(environment: &Environment) -> Self {
        Self {
            settings: Settings::new(environment),
            icons: environment.icons.clone().unwrap_or_else(icon_directories),
        }
    }

    pub(super) fn probe(&self) -> Result<(), NativeError> {
        self.settings.get(INTERFACE, "color-scheme").map(drop)
    }

    fn key(setting: &str) -> Result<&'static str, NativeError> {
        match setting {
            GTK_COLOR_SCHEME => Ok("color-scheme"),
            CURSOR_THEME => Ok("cursor-theme"),
            _ => Err(unknown_intent(GTK_ADAPTER, setting)),
        }
    }
}

impl NativeAdapter for GtkAdapter {
    fn id(&self) -> &str {
        GTK_ADAPTER
    }

    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::REVERSIBLE
    }

    fn snapshot(&mut self, setting: &str) -> Result<String, NativeError> {
        self.settings.get(INTERFACE, Self::key(setting)?)
    }

    fn apply(&mut self, setting: &str, value: &str) -> Result<(), NativeError> {
        let key = Self::key(setting)?;
        let value = match (setting, value) {
            (GTK_COLOR_SCHEME, "dark") => "prefer-dark",
            (GTK_COLOR_SCHEME, "light") => "prefer-light",
            (GTK_COLOR_SCHEME, "default") => "default",
            (GTK_COLOR_SCHEME, _) => {
                return Err(failure(format!(
                    "a GTK colour scheme is dark, light or default, not {value:?}"
                )));
            }
            _ => {
                let name = check_name("cursor theme", value)?;
                // GTK takes any name and shows its built-in cursor instead.
                if !self
                    .icons
                    .iter()
                    .any(|dir| dir.join(name).join("cursors").is_dir())
                {
                    return Err(failure(format!("the cursor theme {name} is not installed")));
                }
                name
            }
        };
        self.settings.set(INTERFACE, key, &quoted(value))
    }

    fn restore(&mut self, setting: &str, snapshot: &str) -> Result<(), NativeError> {
        self.settings.set(INTERFACE, Self::key(setting)?, snapshot)
    }
}
