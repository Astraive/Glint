//! CAP-007: the core gets the right platform adapter for its session, says why
//! something is not offered, and follows changes while it runs. The sessions
//! are environment fixtures and the changing hosts are mocks: this shows what
//! Glint does with a platform, not that the platform is supported.

use std::sync::Arc;
use std::time::Duration;

use glint_core::{
    CoreIpc, PlatformAdapter, PlatformRegistry, PlatformSession, RuntimeOptions, ShutdownReason,
    ShutdownSignal, operation_channel, platform_runtime,
};
use glint_platform::mock::MockAdapter;
use glint_platform::{
    Availability, Capability, CapabilityError, CapabilityErrorCode, CapabilityId,
    CapabilityRequirements, CapabilityService, CheckOutcome, IntegrationEffect, UnavailableKind,
    evaluate,
};
use glint_tests::{FakeHost, Sandbox, installable_theme};

/// The registry `glint-daemon` builds.
fn native() -> PlatformRegistry {
    PlatformRegistry::new()
        .with(glint_windows::platform_adapter)
        .with(glint_linux::platform_adapter)
        .with(glint_macos::platform_adapter)
}

fn linux(variables: &[(&str, &str)]) -> PlatformSession {
    variables
        .iter()
        .fold(PlatformSession::new("linux"), |session, (name, value)| {
            session.with(*name, *value)
        })
}

fn hyprland() -> PlatformSession {
    linux(&[
        ("XDG_SESSION_TYPE", "wayland"),
        ("XDG_CURRENT_DESKTOP", "Hyprland"),
        ("HYPRLAND_INSTANCE_SIGNATURE", "abc_1"),
    ])
}

fn gnome() -> PlatformSession {
    linux(&[
        ("XDG_SESSION_TYPE", "wayland"),
        ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"),
    ])
}

fn kde() -> PlatformSession {
    linux(&[
        ("XDG_SESSION_TYPE", "wayland"),
        ("XDG_CURRENT_DESKTOP", "KDE"),
    ])
}

fn id(text: &str) -> CapabilityId {
    CapabilityId::parse(text).unwrap()
}

fn reason(service: &CapabilityService<Arc<dyn PlatformAdapter>>, capability: &str) -> String {
    match service.availability(&id(capability)) {
        Availability::Unavailable { reason } => {
            format!("{}: {}", reason.kind().code(), reason.detail())
        }
        other => panic!("{capability} is {other:?}"),
    }
}

#[test]
fn every_session_gets_its_adapter_and_nothing_is_offered_without_a_provider() {
    for (session, name) in [
        (PlatformSession::new("windows"), "windows"),
        (PlatformSession::new("macos"), "macos"),
        (hyprland(), "linux-hyprland"),
        (gnome(), "linux-gnome"),
        (kde(), "linux-kde"),
        (
            linux(&[("SWAYSOCK", "/s"), ("WAYLAND_DISPLAY", "wayland-1")]),
            "linux-sway",
        ),
        (linux(&[("DISPLAY", ":0")]), "linux-x11"),
        (linux(&[]), "linux"),
        (PlatformSession::new("freebsd"), "unsupported"),
    ] {
        let adapter = native().select(&session);
        assert_eq!(adapter.name(), name, "{session:?}");
        let mut service = CapabilityService::new(adapter);
        service.refresh().unwrap();
        assert!(service.snapshot().iter().count() > 0, "{name}");
        for capability in service.snapshot().iter() {
            match &capability.availability {
                Availability::Unavailable { reason } => {
                    assert!(!reason.detail().trim().is_empty(), "{name}: {capability:?}");
                }
                // Whatever the machine that runs this test has. Only the
                // adapter of its own system can offer anything.
                usable => {
                    let mut provided = vec!["system.", "native.", "desktop.windows."];
                    // The only surface host (WIN-003).
                    if name == "windows" {
                        provided.extend(["surface.", "host."]);
                    }
                    let provided = provided
                        .iter()
                        .any(|start| capability.id.as_str().starts_with(start));
                    assert!(
                        provided && session.os() == std::env::consts::OS,
                        "{name}: {usable:?} {capability:?} without a provider"
                    );
                }
            }
        }
    }
}

#[test]
fn the_reason_depends_on_the_session() {
    let service = |session: &PlatformSession| {
        let mut service = CapabilityService::new(native().select(session));
        service.refresh().unwrap();
        service
    };
    let on_gnome = reason(&service(&gnome()), "host.layer-shell");
    assert_eq!(
        on_gnome,
        "unsupported-session: GNOME does not offer the layer-shell protocol, \
         so Glint can only open ordinary windows here"
    );
    let on_x11 = reason(&service(&linux(&[("DISPLAY", ":0")])), "host.layer-shell");
    assert!(
        on_x11.starts_with("unsupported-session: Only Wayland"),
        "{on_x11}"
    );
    // These compositors have the protocol; what is missing is Glint's part.
    for session in [hyprland(), kde()] {
        let missing = reason(&service(&session), "host.layer-shell");
        assert!(
            missing.starts_with("unknown-capability: This build"),
            "{missing}"
        );
    }
    let elsewhere = reason(&service(&PlatformSession::new("freebsd")), "surface.panel");
    assert_eq!(
        elsewhere,
        "unsupported-platform: Glint has no adapter for freebsd"
    );
}

fn usable(name: &str, capabilities: &[&str]) -> MockAdapter {
    capabilities
        .iter()
        .fold(MockAdapter::new(name), |adapter, capability| {
            adapter.with(Capability::new(
                id(capability),
                Availability::Supported,
                IntegrationEffect::GlintOwnedUi,
            ))
        })
}

/// The mocked hosts of the matrix, once providers exist: which window
/// mechanism each one offers.
fn mocked() -> PlatformRegistry {
    let desktop = |session: &PlatformSession, name: &str| {
        session
            .variable("XDG_CURRENT_DESKTOP")
            .is_some_and(|desktop| desktop.contains(name))
    };
    let offer = |takes: bool, name: &str, capabilities: &[&str]| {
        takes.then(|| -> Arc<dyn PlatformAdapter> { Arc::new(usable(name, capabilities)) })
    };
    PlatformRegistry::new()
        .with(move |session| {
            offer(
                session.os() == "windows",
                "mock-windows",
                &["host.appbar", "host.transparent-overlay"],
            )
        })
        .with(move |session| {
            offer(
                desktop(session, "Hyprland") || desktop(session, "KDE"),
                "mock-layer-shell",
                &["host.layer-shell", "host.transparent-overlay"],
            )
        })
        .with(move |session| {
            offer(
                session.os() == "macos",
                "mock-macos",
                &["host.transparent-overlay"],
            )
        })
}

#[test]
fn each_mocked_environment_uses_what_it_has_or_the_declared_fallback() {
    let manifest = std::fs::read_to_string(installable_theme().join("glint.json")).unwrap();
    let mut manifest = glint_schema::parse_theme_manifest(&manifest).unwrap();
    manifest.required_capabilities = vec!["host.appbar".into()];
    manifest.optional_capabilities.clear();
    let requirements = CapabilityRequirements::from_manifest(&manifest)
        .unwrap()
        .with_fallback(&id("host.appbar"), id("host.layer-shell"))
        .with_fallback(&id("host.appbar"), id("host.transparent-overlay"));

    for (session, adapter, fallback) in [
        (PlatformSession::new("windows"), "mock-windows", None),
        (hyprland(), "mock-layer-shell", Some("host.layer-shell")),
        (kde(), "mock-layer-shell", Some("host.layer-shell")),
        (
            PlatformSession::new("macos"),
            "mock-macos",
            Some("host.transparent-overlay"),
        ),
    ] {
        let mut service = CapabilityService::new(mocked().select(&session));
        service.refresh().unwrap();
        assert_eq!(service.snapshot().adapter(), adapter);
        let report = evaluate(&requirements, service.snapshot()).unwrap();
        let expected = match fallback {
            None => CheckOutcome::Available,
            Some(fallback) => CheckOutcome::Fallback {
                fallback: id(fallback),
            },
        };
        assert_eq!(report.checks()[0].outcome, expected, "{adapter}");
    }

    // No mock takes GNOME, so nothing stands in and the theme is refused.
    let mut service = CapabilityService::new(mocked().select(&gnome()));
    service.refresh().unwrap();
    assert_eq!(service.snapshot().adapter(), "unsupported");
    let refusal = evaluate(&requirements, service.snapshot()).unwrap_err();
    assert_eq!(refusal.blockers().len(), 1);
    assert_eq!(
        refusal.blockers()[0].error.code(),
        CapabilityErrorCode::UnsupportedPlatform
    );
}

/// What a client of the core sees of one capability.
fn wire(ipc: &CoreIpc, capability: &str) -> String {
    let capabilities = ipc.hub().snapshot().1.capabilities.unwrap();
    capabilities
        .states
        .iter()
        .find(|state| state.id == capability)
        .map_or_else(|| "absent".to_owned(), |state| state.state.clone())
}

#[test]
fn an_unplugged_monitor_and_a_denied_capability_reach_the_shell_and_clients() {
    let sandbox = Sandbox::new();
    let host = FakeHost::supporting(&["surface.panel", "system.network.read"]);
    let panel = id("surface.panel");
    let ipc = CoreIpc::new();
    let observer = ipc.clone();
    let mut core = host
        .core(&sandbox)
        .with_observer(move |event| observer.observe(event));
    ipc.publish_ready(core.start().unwrap());
    assert_eq!(host.surfaces.open_surfaces(), ["panel"]);
    assert!(!core.refresh_capabilities(), "nothing changed");
    let sequence = ipc.hub().snapshot().0;

    host.adapter
        .remove_device(&panel, "The monitor was unplugged")
        .unwrap();
    host.adapter
        .revoke_permission(&id("system.network.read"))
        .unwrap();
    assert!(core.refresh_capabilities());
    assert!(host.surfaces.open_surfaces().is_empty());
    assert_eq!(wire(&ipc, "surface.panel"), "hardware-unavailable");
    assert_eq!(wire(&ipc, "system.network.read"), "permission-required");
    let (after, snapshot) = ipc.hub().snapshot();
    assert!(after > sequence);
    let theme = snapshot.theme.unwrap();
    assert!(theme.surfaces.is_empty());
    assert!(theme.skipped.contains(&"panel".to_owned()));

    // The monitor is back; the permission is not.
    host.adapter
        .set_availability(&panel, Availability::Supported)
        .unwrap();
    assert!(core.refresh_capabilities());
    assert_eq!(host.surfaces.open_surfaces(), ["panel"]);
    assert_eq!(wire(&ipc, "surface.panel"), "supported");
    assert_eq!(wire(&ipc, "system.network.read"), "permission-required");

    // An adapter that stops answering takes everything away, once.
    host.adapter.fail_with(Some(CapabilityError::new(
        CapabilityErrorCode::Timeout,
        None,
        "the mock hangs",
    )));
    assert!(core.refresh_capabilities());
    assert!(!core.refresh_capabilities());
    assert!(host.surfaces.open_surfaces().is_empty());
    let capabilities = ipc.hub().snapshot().1.capabilities.unwrap();
    assert_eq!(capabilities.usable, 0);
    assert_eq!(capabilities.discovery_error.as_deref(), Some("timeout"));
    assert!(core.shutdown(ShutdownReason::Requested).unwrap().is_clean());
}

#[test]
fn a_serving_core_refreshes_by_itself() {
    let sandbox = Sandbox::new();
    let adapter = usable("mock", &["surface.panel"]);
    let mut options = RuntimeOptions::with_paths(sandbox.paths());
    options.capability_refresh = Duration::from_millis(50);
    let signal = ShutdownSignal::new();
    let stop = signal.clone();
    let panel = id("surface.panel");
    let mut core =
        platform_runtime(Arc::new(adapter.clone()), options).with_observer(move |event| {
            // Stops the core when the change arrives, or after the wait below.
            if event
                .to_string()
                .starts_with("capabilities adapter mock: 1 advertised, 0 usable")
            {
                stop.trigger(ShutdownReason::Requested);
            }
        });
    core.start().unwrap();
    adapter
        .set_availability(
            &panel,
            Availability::unavailable(UnavailableKind::Conflict, "another panel is there").unwrap(),
        )
        .unwrap();
    let late = signal.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        late.trigger(ShutdownReason::ControlChannelClosed);
    });
    let (_operations, inbox) = operation_channel();
    let report = core.run_serving(&signal, &inbox).unwrap();
    assert_eq!(report.reason, ShutdownReason::Requested);
}
