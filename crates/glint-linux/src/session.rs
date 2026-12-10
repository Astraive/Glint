//! Normalize Linux session environment hints supplied by the caller.

use crate::{LayerShellAdvertisement, WaylandRegistry, capabilities};

/// Selected environment values observed by the caller; unset is represented by
/// None. Discovery reads no process environment of its own.
#[derive(Debug, Default, Clone, Copy)]
pub struct SessionEnvironment<'a> {
    /// XDG_SESSION_TYPE, which takes precedence over display hints.
    pub xdg_session_type: Option<&'a str>,
    /// WAYLAND_DISPLAY; used as a presence hint, never as an endpoint.
    pub wayland_display: Option<&'a str>,
    /// DISPLAY; used as a presence hint, never as an endpoint.
    pub display: Option<&'a str>,
    /// XDG_CURRENT_DESKTOP, a colon-separated desktop list.
    pub xdg_current_desktop: Option<&'a str>,
    /// XDG_SESSION_DESKTOP, used when the primary list has no nonblank token.
    pub xdg_session_desktop: Option<&'a str>,
    /// XDG_RUNTIME_DIR, used only to form a candidate Hyprland command path.
    pub xdg_runtime_dir: Option<&'a str>,
    /// HYPRLAND_INSTANCE_SIGNATURE, a hint and single path component.
    pub hyprland_instance_signature: Option<&'a str>,
    /// SWAYSOCK; used only as a compositor identity hint.
    pub sway_sock: Option<&'a str>,
    /// NIRI_SOCKET; used only as a compositor identity hint.
    pub niri_socket: Option<&'a str>,
}

/// Display protocol indicated by the supplied observations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionKind {
    /// Wayland, including one with an XWayland display.
    Wayland,
    /// X11.
    X11,
    /// The caller explicitly identified another session type.
    Unsupported,
    /// No session type was observed, or the display hints conflict.
    Unknown,
}

/// Known compositor identity inferred from session hints, not a live probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Compositor {
    /// Hyprland.
    Hyprland,
    /// Sway.
    Sway,
    /// Niri.
    Niri,
    /// KDE's KWin compositor.
    KWin,
    /// GNOME's Mutter compositor.
    Mutter,
    /// No unambiguous known compositor could be inferred.
    Unknown,
}

/// Desktop environment, kept separate from compositor identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DesktopEnvironment {
    /// KDE Plasma.
    KdePlasma,
    /// GNOME.
    Gnome,
    /// A desktop label was present but does not name KDE Plasma or GNOME.
    Other,
    /// No desktop environment identified, or known desktop labels conflict.
    Unknown,
}

/// An internal session discovery result; not serialized or published as
/// usable host capabilities.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SessionDiscovery {
    /// Display protocol or explicit lack of one supported by this classifier.
    pub kind: SessionKind,
    /// Known compositor, if inferable from the supplied hints.
    pub compositor: Compositor,
    /// Desktop environment, independently of compositor.
    pub desktop: DesktopEnvironment,
    /// Layer-shell advertisement in the supplied Wayland observation.
    pub layer_shell: LayerShellAdvertisement,
    /// Lexical Linux path for Hyprland's command socket, if applicable.
    /// No existence, ownership, socket type, or connectivity is verified.
    pub hyprland_command_socket_candidate: Option<String>,
}

pub(crate) fn discover(
    environment: &SessionEnvironment<'_>,
    registry: WaylandRegistry<'_>,
) -> SessionDiscovery {
    let kind = session_kind(environment, registry);
    let desktop_names = environment
        .xdg_current_desktop
        .filter(|names| desktop_tokens(names).next().is_some())
        .or(environment.xdg_session_desktop)
        .unwrap_or_default();
    let desktop = desktop_environment(desktop_names);
    let compositor = compositor(kind, desktop, desktop_names, environment);
    SessionDiscovery {
        kind,
        compositor,
        desktop,
        layer_shell: capabilities::layer_shell(kind, registry),
        hyprland_command_socket_candidate: if kind == SessionKind::Wayland
            && compositor == Compositor::Hyprland
        {
            hyprland_command_path(environment)
        } else {
            None
        },
    }
}

fn session_kind(
    environment: &SessionEnvironment<'_>,
    registry: WaylandRegistry<'_>,
) -> SessionKind {
    if let Some(declared) = nonblank(environment.xdg_session_type) {
        if declared.eq_ignore_ascii_case("wayland") {
            return SessionKind::Wayland;
        }
        if declared.eq_ignore_ascii_case("x11") {
            return SessionKind::X11;
        }
        return SessionKind::Unsupported;
    }

    if matches!(registry, WaylandRegistry::Globals(_)) {
        return SessionKind::Wayland;
    }
    match (
        nonblank(environment.wayland_display).is_some(),
        nonblank(environment.display).is_some(),
    ) {
        (true, false) => SessionKind::Wayland,
        (false, true) => SessionKind::X11,
        _ => SessionKind::Unknown,
    }
}

fn nonblank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn desktop_tokens(names: &str) -> impl Iterator<Item = &str> {
    names
        .split(':')
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn desktop_environment(names: &str) -> DesktopEnvironment {
    let recognized = desktop_tokens(names).filter_map(|name| match &*name.to_ascii_lowercase() {
        "kde" | "plasma" => Some(DesktopEnvironment::KdePlasma),
        "gnome" => Some(DesktopEnvironment::Gnome),
        _ => None,
    });
    match single_identity(recognized) {
        Ok(Some(desktop)) => desktop,
        Ok(None) if desktop_tokens(names).any(|name| named_compositor(name).is_none()) => {
            DesktopEnvironment::Other
        }
        _ => DesktopEnvironment::Unknown,
    }
}

fn compositor(
    kind: SessionKind,
    desktop: DesktopEnvironment,
    names: &str,
    environment: &SessionEnvironment<'_>,
) -> Compositor {
    let named = desktop_tokens(names)
        .filter_map(named_compositor)
        .filter_map(|(compositor, required_kind)| {
            required_kind
                .is_none_or(|required_kind| required_kind == kind)
                .then_some(compositor)
        });
    match kind {
        SessionKind::Wayland => {
            let signals = [
                valid_signature(environment.hyprland_instance_signature)
                    .map(|_| Compositor::Hyprland),
                nonblank(environment.sway_sock).map(|_| Compositor::Sway),
                nonblank(environment.niri_socket).map(|_| Compositor::Niri),
            ];
            match single_identity(named.chain(signals.into_iter().flatten())) {
                Ok(Some(compositor)) => compositor,
                Ok(None) => match desktop {
                    DesktopEnvironment::KdePlasma => Compositor::KWin,
                    DesktopEnvironment::Gnome => Compositor::Mutter,
                    _ => Compositor::Unknown,
                },
                Err(()) => Compositor::Unknown,
            }
        }
        SessionKind::X11 => single_identity(
            named.filter(|name| matches!(name, Compositor::KWin | Compositor::Mutter)),
        )
        .ok()
        .flatten()
        .unwrap_or(Compositor::Unknown),
        _ => Compositor::Unknown,
    }
}

// Preserve protocol-specific aliases as compositor labels for desktop
// classification, even if they are incompatible with the resolved session.
fn named_compositor(name: &str) -> Option<(Compositor, Option<SessionKind>)> {
    let identity = match &*name.to_ascii_lowercase() {
        "hyprland" => (Compositor::Hyprland, None),
        "sway" => (Compositor::Sway, None),
        "niri" => (Compositor::Niri, None),
        "kwin" => (Compositor::KWin, None),
        "kwin_wayland" => (Compositor::KWin, Some(SessionKind::Wayland)),
        "kwin_x11" => (Compositor::KWin, Some(SessionKind::X11)),
        "mutter" | "gnome-shell" => (Compositor::Mutter, None),
        _ => return None,
    };
    Some(identity)
}

fn single_identity<T: Eq>(mut values: impl Iterator<Item = T>) -> Result<Option<T>, ()> {
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.all(|value| value == first) {
        Ok(Some(first))
    } else {
        Err(())
    }
}

fn valid_signature(signature: Option<&str>) -> Option<&str> {
    signature.filter(|value| {
        !value.is_empty()
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

fn hyprland_command_path(environment: &SessionEnvironment<'_>) -> Option<String> {
    let signature = valid_signature(environment.hyprland_instance_signature)?;
    // Form the Linux spelling on every CI host. Do not inspect this path or
    // fall back to the home directory or a shared temporary directory.
    let runtime = environment.xdg_runtime_dir?.trim_end_matches('/');
    let components = runtime.strip_prefix('/')?;
    if components.split('/').any(|component| {
        component.is_empty()
            || matches!(component, "." | "..")
            || component.contains(char::is_control)
    }) {
        return None;
    }
    Some(format!("{runtime}/hypr/{signature}/.socket.sock"))
}
