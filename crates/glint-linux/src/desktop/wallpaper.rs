//! The wallpaper of the sessions that have a documented way to read, set and
//! restore it (LNX-005): GNOME through GSettings, Plasma through its desktop
//! scripting interface on D-Bus. Every other session says so.

use std::path::Path;

use glint_installer::{NativeError, NativeErrorKind};
use glint_system::wallpaper::WallpaperBackend;
use serde::{Deserialize, Serialize};

use super::gtk::{Settings, quoted};
use super::{failure, native_error, unsupported_session};
use crate::dbus::{Connection, Value};
use crate::environment::Environment;
use crate::system::bus_error;
use crate::{Compositor, DesktopEnvironment, SessionDiscovery, SessionKind};

/// ID of the adapter.
pub const WALLPAPER_ADAPTER: &str = "linux.wallpaper";

const BACKGROUND: &str = "org.gnome.desktop.background";
/// GNOME shows one picture on all displays; the second is for dark mode and is
/// missing before GNOME 42.
const PICTURES: [&str; 2] = ["picture-uri", "picture-uri-dark"];
/// How the picture fills the display. With `none` GNOME shows a colour only.
const OPTIONS: &str = "picture-options";
/// The one display of a desktop that does not tell them apart.
const ALL: &str = "all";

const PLASMA: &str = "org.kde.plasmashell";
const IMAGE_PLUGIN: &str = "org.kde.image";

/// How this session sets its wallpaper.
pub enum LinuxWallpaper {
    #[doc(hidden)]
    Gnome(GnomeWallpaper),
    #[doc(hidden)]
    Plasma(PlasmaWallpaper),
    /// Not at all, and why.
    Unsupported(String),
}

#[doc(hidden)]
pub struct GnomeWallpaper(Settings);

#[doc(hidden)]
pub struct PlasmaWallpaper(Option<String>);

/// The values of GNOME, by key.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GnomeState(Vec<(String, String)>);

/// The wallpaper of one Plasma screen.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlasmaState {
    screen: i64,
    plugin: String,
    image: String,
}

impl LinuxWallpaper {
    /// The way `session` has.
    pub fn of(session: &SessionDiscovery, environment: &Environment) -> Self {
        match session.desktop {
            DesktopEnvironment::Gnome => Self::Gnome(GnomeWallpaper(Settings::new(environment))),
            DesktopEnvironment::KdePlasma => {
                Self::Plasma(PlasmaWallpaper(environment.session_bus.clone()))
            }
            _ => Self::Unsupported(match (session.kind, session.compositor) {
                (_, Compositor::Hyprland | Compositor::Sway | Compositor::Niri) => {
                    "a separate program shows the wallpaper here, and it cannot be asked for the \
                     one to restore"
                        .to_owned()
                }
                (SessionKind::Unknown | SessionKind::Unsupported, _) => {
                    "this is no desktop session".to_owned()
                }
                _ => "this desktop has no wallpaper setting that Glint knows".to_owned(),
            }),
        }
    }

    pub(super) fn probe(&self) -> Result<(), NativeError> {
        self.displays().map(drop)
    }
}

impl WallpaperBackend for LinuxWallpaper {
    fn displays(&self) -> Result<Vec<String>, NativeError> {
        match self {
            Self::Gnome(gnome) => gnome
                .0
                .get(BACKGROUND, PICTURES[0])
                .map(|_| vec![ALL.to_owned()]),
            Self::Plasma(plasma) => Ok(plasma
                .screens()?
                .iter()
                .map(|state| state.screen.to_string())
                .collect()),
            Self::Unsupported(why) => Err(unsupported_session(why)),
        }
    }

    fn get(&self, display: &str) -> Result<String, NativeError> {
        match self {
            Self::Gnome(gnome) => {
                let first = gnome.0.get(BACKGROUND, PICTURES[0])?;
                let mut state = vec![(PICTURES[0].to_owned(), first)];
                for key in gnome.other_keys()? {
                    state.push((key.to_owned(), gnome.0.get(BACKGROUND, key)?));
                }
                to_json(&GnomeState(state))
            }
            Self::Plasma(plasma) => {
                let screens = plasma.screens()?;
                let state = screens
                    .iter()
                    .find(|state| state.screen.to_string() == display)
                    .ok_or_else(|| {
                        NativeError::new(NativeErrorKind::Unavailable, "the screen is gone")
                    })?;
                to_json(state)
            }
            Self::Unsupported(why) => Err(unsupported_session(why)),
        }
    }

    fn set(&mut self, display: &str, picture: &Path) -> Result<(), NativeError> {
        let address = file_address(picture)?;
        match self {
            Self::Gnome(gnome) => {
                gnome.0.set(BACKGROUND, PICTURES[0], &quoted(&address))?;
                for key in gnome.other_keys()? {
                    if key != OPTIONS {
                        gnome.0.set(BACKGROUND, key, &quoted(&address))?;
                    } else if gnome.0.get(BACKGROUND, key)? == quoted("none") {
                        gnome.0.set(BACKGROUND, key, &quoted("zoom"))?;
                    }
                }
                Ok(())
            }
            Self::Plasma(plasma) => plasma.write(&PlasmaState {
                screen: display.parse().map_err(|_| failure("no such screen"))?,
                plugin: IMAGE_PLUGIN.to_owned(),
                image: address,
            }),
            Self::Unsupported(why) => Err(unsupported_session(why)),
        }
    }

    fn restore(&mut self, _display: &str, state: &str) -> Result<(), NativeError> {
        match self {
            Self::Gnome(gnome) => {
                let GnomeState(values) = from_json(state)?;
                for (key, value) in values {
                    if !PICTURES.contains(&key.as_str()) && key != OPTIONS {
                        return Err(failure("the recorded wallpaper is not one of GNOME"));
                    }
                    gnome.0.set(BACKGROUND, &key, &value)?;
                }
                Ok(())
            }
            Self::Plasma(plasma) => plasma.write(&from_json(state)?),
            Self::Unsupported(why) => Err(unsupported_session(why)),
        }
    }
}

impl GnomeWallpaper {
    /// Those besides the first that belong to the picture in this version.
    fn other_keys(&self) -> Result<Vec<&'static str>, NativeError> {
        let mut keys = Vec::new();
        for key in [PICTURES[1], OPTIONS] {
            if self.0.has(BACKGROUND, key)? {
                keys.push(key);
            }
        }
        Ok(keys)
    }
}

impl PlasmaWallpaper {
    /// Runs one of the scripts below in Plasma. Values go in as JSON, which is
    /// a literal of the scripting language, so none of them is run.
    fn evaluate(&self, script: &str) -> Result<String, NativeError> {
        let address = self.0.as_deref().ok_or_else(|| {
            NativeError::new(
                NativeErrorKind::Unavailable,
                "this session has no message bus",
            )
        })?;
        let refused = |error| native_error(&bus_error("Plasma", &error));
        let mut bus = Connection::open(address).map_err(refused)?.only_running();
        let output = bus
            .call(
                PLASMA,
                "/PlasmaShell",
                "org.kde.PlasmaShell",
                "evaluateScript",
                &[script],
            )
            .map_err(refused)?;
        Ok(output
            .first()
            .and_then(Value::text)
            .unwrap_or_default()
            .to_owned())
    }

    fn screens(&self) -> Result<Vec<PlasmaState>, NativeError> {
        let output = self.evaluate(&format!(
            "var found = [];
             desktops().forEach(function (desktop) {{
               if (desktop.screen < 0) return;
               desktop.currentConfigGroup = ['Wallpaper', '{IMAGE_PLUGIN}', 'General'];
               found.push({{ screen: desktop.screen, plugin: String(desktop.wallpaperPlugin),
                            image: String(desktop.readConfig('Image')) }});
             }});
             print(JSON.stringify(found));"
        ))?;
        from_json(output.trim())
    }

    /// Only the picture plugin's own setting is written, so the settings of
    /// another plugin are untouched when it comes back.
    fn write(&self, state: &PlasmaState) -> Result<(), NativeError> {
        let wanted = to_json(state)?;
        self.evaluate(&format!(
            "var wanted = {wanted};
             desktops().forEach(function (desktop) {{
               if (desktop.screen !== wanted.screen) return;
               desktop.currentConfigGroup = ['Wallpaper', '{IMAGE_PLUGIN}', 'General'];
               desktop.writeConfig('Image', wanted.image);
               desktop.wallpaperPlugin = wanted.plugin;
             }});"
        ))?;
        let now = self.screens()?;
        let kept = now
            .iter()
            .find(|now| now.screen == state.screen)
            .is_some_and(|now| now.plugin == state.plugin && now.image == state.image);
        if kept {
            Ok(())
        } else {
            Err(failure("Plasma did not take the wallpaper"))
        }
    }
}

fn to_json(value: &impl Serialize) -> Result<String, NativeError> {
    serde_json::to_string(value).map_err(|error| failure(error.to_string()))
}

fn from_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, NativeError> {
    serde_json::from_str(text).map_err(|error| failure(format!("an unreadable wallpaper: {error}")))
}

/// `path` as a `file:` address.
fn file_address(path: &Path) -> Result<String, NativeError> {
    let path = path
        .to_str()
        .ok_or_else(|| failure("the picture's path is not Unicode"))?;
    let mut address = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(address)
}
