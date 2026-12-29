//! WIN-004, RND-003, RND-004 through the whole core: a host with pages asks for
//! their documents, the pages talk to the core through the bridge, and one that
//! keeps crashing ends in safe mode. The host is in memory; what a real window
//! does is `crates/glint-windows/tests/surface_host.rs`.

mod support;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glint_core::{
    Daemon, HeadlessBackend, LifecycleEvent, ShutdownReason, ShutdownSignal, ThemeOperation,
    operation_channel, warnings,
};
use glint_events::{SystemEvent, Topic, Volume};
use glint_platform::{Accessibility, CapabilityError, CapabilityErrorCode};
use glint_schema::{ColorScheme, Platform};
use glint_surfaces::{Bounds, RenderContext, SurfaceEvent};
use glint_system::native::{AudioBackend, Changed, SystemBackend, Watch};
use serde_json::{Value, json};
use support::*;

const THEME: &str = "dev.example.crash";
/// `shell.safe_mode_after_crashes`, unless the user changes it.
const CRASHES: usize = 5;

/// A computer without any device.
struct Bare;

impl AudioBackend for Bare {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        Err(CapabilityError::new(
            CapabilityErrorCode::HardwareUnavailable,
            None,
            "no output",
        ))
    }
    fn set_volume(&self, _: Option<u8>, _: Option<bool>) -> Result<Volume, CapabilityError> {
        self.volume()
    }
}

impl SystemBackend for Bare {
    fn read(&self, _: Topic) -> Result<SystemEvent, CapabilityError> {
        self.volume().map(SystemEvent::Volume)
    }
    fn watch(&self, _: Topic, _: Changed) -> Result<Watch, CapabilityError> {
        Err(self.volume().unwrap_err())
    }
}

fn wanted(page: &str) -> SurfaceEvent {
    SurfaceEvent::PageWanted {
        page: page.to_owned(),
        context: Box::new(RenderContext {
            platform: Platform::Windows,
            scale: 1.5,
            bounds: Bounds {
                x: 0,
                y: 0,
                width: 1280,
                height: 40,
            },
            reduced_motion: false,
            locale: "en-GB".to_owned(),
            scheme: ColorScheme::Dark,
        }),
    }
}

/// The user and the windows, on another thread than the core.
struct Screen(HeadlessBackend);

impl Screen {
    fn until<T>(&self, what: &str, mut look: impl FnMut(&HeadlessBackend) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(found) = look(&self.0) {
                return found;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("not in time: {what}");
    }

    /// Waits for document number `count` of `page` and returns its token.
    fn token(&self, page: &str, count: usize) -> String {
        self.until(&format!("document {count} of {page}"), |host| {
            let scripts: Vec<String> = host
                .loaded()
                .into_iter()
                .filter(|(loaded, _)| loaded == page)
                .map(|(_, script)| script)
                .collect();
            let script = scripts.get(count - 1)?;
            let (_, rest) = script.split_once("let token = '")?;
            Some(rest.split_once('\'')?.0.to_owned())
        })
    }

    fn ask(&self, page: &str, token: &str, method: &str, params: Value) -> Value {
        let request = json!({
            "version": 1, "requestId": "r", "method": method, "params": params,
        });
        self.0.emit(SurfaceEvent::Message {
            page: page.to_owned(),
            text: format!("glint.bridge {token} {request}"),
        });
        self.until(method, |host| {
            host.take_posted()
                .into_iter()
                .filter(|(to, _)| to == page)
                .filter_map(|(_, text)| serde_json::from_str::<Value>(&text).ok())
                .find(|answer| answer["requestId"] == "r")
        })
    }
}

/// Runs the core while `user` acts, and returns its events and what `user` did.
fn serve<T: Send + 'static>(
    mut runtime: TestRuntime,
    backend: HeadlessBackend,
    user: impl FnOnce(&Screen) -> T + Send + 'static,
) -> (Vec<LifecycleEvent>, T) {
    let signal = ShutdownSignal::new();
    let stop = signal.clone();
    let user = thread::spawn(move || {
        struct Stop(ShutdownSignal);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.trigger(ShutdownReason::Requested);
            }
        }
        // Also when an assertion fails.
        let _stop = Stop(stop);
        user(&Screen(backend))
    });
    let (_operations, inbox) = operation_channel();
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    assert!(report.is_clean());
    (runtime.events().to_vec(), user.join().unwrap())
}

#[test]
fn a_page_reaches_the_core_only_through_the_bridge() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let capabilities = ["surface.panel", "surface.launcher", "surface.custom"];
    let mut runtime = home
        .runtime(Daemon::new(host(&capabilities)), &backend)
        .with_system(Arc::new(Bare));
    runtime.start().unwrap();
    // The bundled default theme stands in, and the shell knows its files.
    let ready = runtime.ready_report().unwrap();
    assert!(ready.theme.is_fallback() && ready.theme.is_all_bundled());
    assert!(ready.theme.contents.contains_key("panel"));

    serve(runtime, backend, |screen| {
        screen.0.emit(wanted("panel"));
        let token = screen.token("panel", 1);
        let context = screen.ask("panel", &token, "theme.context.get", json!({}));
        assert_eq!(context["value"]["scale"], 1.5, "{context}");
        assert_eq!(context["value"]["platform"], "windows");

        // The launcher starts hidden; its own theme may open it.
        assert!(!screen.0.visible_surfaces().contains(&"launcher".to_owned()));
        let toggled = screen.ask(
            "panel",
            &token,
            "surfaces.toggle",
            json!({"id": "launcher"}),
        );
        assert_eq!(toggled["ok"], true, "{toggled}");
        assert!(screen.0.visible_surfaces().contains(&"launcher".to_owned()));
        // Escape.
        screen.0.emit(SurfaceEvent::Dismissed {
            page: "launcher".to_owned(),
        });
        screen.until("the launcher is dismissed", |host| {
            (!host.visible_surfaces().contains(&"launcher".to_owned())).then_some(())
        });

        // Declared and allowed, but the computer has no output.
        let audio = screen.ask("panel", &token, "system.audio.set", json!({"percent": 10}));
        assert_eq!(audio["error"]["kind"], "unavailable", "{audio}");
        // Not declared by the theme, whatever the host has.
        let undeclared = screen.ask(
            "panel",
            &token,
            "surfaces.toggle",
            json!({"id": "media-overlay"}),
        );
        assert_eq!(
            undeclared["error"]["kind"], "permission-denied",
            "{undeclared}"
        );
        // Another document's token.
        let forged = screen.ask("panel", &"0".repeat(32), "theme.context.get", json!({}));
        assert_eq!(forged["error"]["kind"], "permission-denied", "{forged}");

        // A new document has a new token, and the old one is worth nothing.
        screen.0.emit(wanted("panel"));
        let next = screen.token("panel", 2);
        assert_ne!(token, next);
        let old = screen.ask("panel", &token, "theme.context.get", json!({}));
        assert_eq!(old["error"]["kind"], "permission-denied", "{old}");
    });
}

/// A11Y-004: also in the page of a native host.
#[test]
fn a_page_gets_the_users_accessibility_settings() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let adapter = host(&["surface.panel"]);
    adapter.set_accessibility(Accessibility {
        reduced_motion: true,
        ..Accessibility::default()
    });
    let mut runtime = home
        .runtime(Daemon::new(adapter), &backend)
        .with_system(Arc::new(Bare));
    runtime.start().unwrap();
    serve(runtime, backend, |screen| {
        screen.0.emit(wanted("panel"));
        let token = screen.token("panel", 1);
        let context = screen.ask("panel", &token, "theme.context.get", json!({}));
        assert_eq!(context["value"]["reducedMotion"], true, "{context}");
        let (_, script) = screen.0.loaded().remove(0);
        assert!(script.contains("--glint-motion-duration-fast: 0ms !important;"));
    });
}

#[test]
fn a_theme_that_keeps_crashing_ends_in_safe_mode() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = home
        .runtime(Daemon::new(host(&["surface.panel"])), &backend)
        .with_system(Arc::new(Bare));
    runtime.start().unwrap();
    home.import(&mut runtime, THEME, "1.0.0", &["panel"], &[]);
    runtime
        .perform(ThemeOperation::Use {
            theme: THEME.into(),
        })
        .unwrap();
    // The apply opened the theme's panel beside the default one.
    let page = backend.visible_surfaces().pop().unwrap();
    let theme = runtime.ready_report().unwrap().theme.clone();
    assert!(!theme.is_all_bundled());

    let (events, ()) = serve(runtime, backend, move |screen| {
        screen.0.emit(wanted(&page));
        for crash in 1..=CRASHES {
            screen.token(&page, crash);
            screen.0.emit(SurfaceEvent::RendererGone {
                page: page.clone(),
                reason: "exited".to_owned(),
            });
        }
        screen.until("the default theme is back", |host| {
            let shown = host.visible_surfaces();
            (shown.len() == 1 && shown[0] != page).then_some(())
        });
        // No restart loop.
        thread::sleep(Duration::from_millis(500));
        assert_eq!(screen.0.loaded().len(), CRASHES);
    });
    let failures = support::warnings(&events)
        .into_iter()
        .filter(|(code, message)| {
            *code == warnings::SURFACE_FAILED && message.contains("its page stopped (exited)")
        })
        .count();
    assert_eq!(failures, CRASHES);
    assert!(events.iter().any(|event| matches!(
        event,
        LifecycleEvent::OperationCompleted { operation, summary }
            if *operation == "safe-mode" && summary.contains("official.default")
    )));
}

#[test]
fn an_old_engine_shows_the_default_theme_only() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(&["surface.panel"])), &backend);
    runtime.start().unwrap();
    home.import(&mut runtime, THEME, "1.0.0", &["panel"], &[]);
    runtime
        .perform(ThemeOperation::Use {
            theme: THEME.into(),
        })
        .unwrap();
    runtime.shutdown(ShutdownReason::Requested).unwrap();

    let backend = HeadlessBackend::new();
    let reason = "WebView2 100 is older than 157; update it";
    backend.set_bundled_only(Some(reason.to_owned()));
    let mut runtime = home.runtime(Daemon::new(host(&["surface.panel"])), &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(ready.theme.theme_id, "official.default");
    assert!(ready.theme.is_fallback());
    let told = support::warnings(runtime.events());
    assert!(told.contains(&(
        warnings::THEME_FALLBACK,
        format!("engine-too-old: {reason}")
    )));
    assert_eq!(backend.visible_surfaces(), ["panel"]);

    // Asking for it is a typed error, and the default theme stays.
    let error = runtime
        .perform(ThemeOperation::Use {
            theme: THEME.into(),
        })
        .unwrap_err();
    assert!(error.to_string().contains(reason), "{error}");
    let glint_core::OperationError::Daemon(error) = error else {
        panic!("{error:?}");
    };
    assert_eq!(error.code().as_str(), "GLINT_DAEMON_THEME_INCOMPATIBLE");
    assert_eq!(
        runtime.ready_report().unwrap().theme.theme_id,
        "official.default"
    );

    // With a new engine the user's choice counts again.
    runtime.shutdown(ShutdownReason::Requested).unwrap();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(&["surface.panel"])), &backend);
    assert_eq!(runtime.start().unwrap().theme.theme_id, THEME);
}
