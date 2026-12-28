//! Where one Linux session keeps its services and tools.

use std::path::PathBuf;

use glint_platform::PlatformSession;
use glint_system::tool::Tool;

/// Where the providers find the session: tests point it at private ones.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// Address of the system bus.
    pub system_bus: Option<String>,
    /// Address of the session bus.
    pub session_bus: Option<String>,
    /// The display of an X11 session. A Wayland session has one as well, for
    /// older programs, but its X server knows nothing about the desktop.
    pub x11_display: Option<String>,
    /// The socket of the local audio server. `pactl` is only asked while it
    /// exists: without a server it would start one, and leave files behind.
    pub audio_socket: Option<PathBuf>,
    /// The directory of the system's tools; the search path when not given.
    pub tools: Option<PathBuf>,
    /// Environment variables for those tools.
    pub variables: Vec<(String, String)>,
    /// Where cursor themes are; the user's and the system's icon directories
    /// when not given.
    pub icons: Option<Vec<PathBuf>>,
}

impl Environment {
    /// The tool `name` from the search path, or from the directory that a test
    /// gives.
    pub(crate) fn tool(&self, name: &str) -> Tool {
        let program = self
            .tools
            .as_ref()
            .map_or_else(|| PathBuf::from(name), |tools| tools.join(name));
        Tool::new(program, self.variables.clone())
    }

    /// The environment of this process's session.
    pub fn of(session: &PlatformSession) -> Self {
        let variable = |name: &str| session.variable(name).map(str::to_owned);
        let x11 = match session.variable("XDG_SESSION_TYPE") {
            Some(kind) if !kind.trim().is_empty() => kind.trim().eq_ignore_ascii_case("x11"),
            _ => session.variable("WAYLAND_DISPLAY").is_none(),
        };
        Self {
            x11_display: variable("DISPLAY").filter(|_| x11),
            system_bus: variable("DBUS_SYSTEM_BUS_ADDRESS"),
            session_bus: variable("DBUS_SESSION_BUS_ADDRESS")
                .or_else(|| variable("XDG_RUNTIME_DIR").map(|dir| format!("unix:path={dir}/bus"))),
            audio_socket: variable("XDG_RUNTIME_DIR")
                .map(|dir| PathBuf::from(dir).join("pulse/native")),
            ..Self::default()
        }
    }
}
