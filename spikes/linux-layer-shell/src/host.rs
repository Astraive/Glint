//! GTK 4 + gtk4-layer-shell + WebKitGTK host and its `--smoke` sequence.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fmt, fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    process::ExitCode,
    rc::Rc,
    time::{Duration, Instant},
};

use glint_linux::{
    Compositor, LinuxAdapter, SessionDiscovery, SessionEnvironment, WaylandRegistry,
    compositors::{ProtocolObservation, sway},
    hyprland::HyprlandProvider,
};
use glint_renderer::{RequestKind, VIOLATION_REPORTER};
use gtk4::{gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde_json::{Value, json};
use webkit6::{
    LoadEvent, NavigationPolicyDecision, NetworkSession, PolicyDecisionType,
    ResponsePolicyDecision, URISchemeRequest, URISchemeResponse, UserContentFilterStore,
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime, WebContext,
    WebView, prelude::*, soup,
};

use crate::bundle::{self, Checks, NAVIGATIONS, ORIGIN, Options, PANEL_HEIGHT, SCHEME, Theme};

enum SpikeError {
    /// The session cannot host the panel (no Wayland layer-shell).
    Unsupported(String),
    /// A GTK or WebKitGTK call failed.
    Failure(String),
}

impl fmt::Display for SpikeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(detail) => write!(f, "unsupported: {detail}"),
            Self::Failure(detail) => write!(f, "failure: {detail}"),
        }
    }
}

/// What the callbacks observed.
#[derive(Default)]
struct Seen {
    finished_loads: Cell<u32>,
    failed_loads: RefCell<Vec<String>>,
    blocked: RefCell<Vec<String>>,
    probes: RefCell<Option<Value>>,
    terminations: RefCell<Vec<String>>,
    layer_shell: Cell<bool>,
    quit: Cell<bool>,
    theme: RefCell<Option<Theme>>,
}

impl Seen {
    fn allows(&self, kind: RequestKind, url: &str) -> bool {
        bundle::allows(&self.theme, &self.blocked, kind, url)
    }
}

pub fn run(options: &Options) -> ExitCode {
    match show(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(match error {
                SpikeError::Unsupported(_) => 3,
                SpikeError::Failure(_) => 1,
            })
        }
    }
}

fn show(options: &Options) -> Result<bool, SpikeError> {
    let started = Instant::now();
    gtk4::init().map_err(|e| SpikeError::Unsupported(e.to_string()))?;
    if !gtk4_layer_shell::is_supported() {
        return Err(SpikeError::Unsupported(
            "this session has no wlr-layer-shell (X11, GNOME, or libgtk4-layer-shell was loaded after libwayland-client)"
                .to_owned(),
        ));
    }
    let session = session();
    observe(
        "gtk",
        format!(
            "{}.{}.{}",
            gtk4::major_version(),
            gtk4::minor_version(),
            gtk4::micro_version()
        ),
    );
    observe(
        "webkitgtk",
        format!(
            "{}.{}.{}",
            webkit6::functions::major_version(),
            webkit6::functions::minor_version(),
            webkit6::functions::micro_version()
        ),
    );
    observe(
        "gtk4_layer_shell",
        format!(
            "{}.{}.{}, protocol version {}",
            gtk4_layer_shell::major_version(),
            gtk4_layer_shell::minor_version(),
            gtk4_layer_shell::micro_version(),
            gtk4_layer_shell::protocol_version()
        ),
    );
    observe(
        "session",
        format!("{:?} / {:?}", session.kind, session.compositor),
    );

    let seen = Rc::new(Seen::default());
    let mut page = format!("{ORIGIN}panel.html");
    if let Some(path) = &options.theme {
        let theme = Theme::open(path).map_err(SpikeError::Failure)?;
        page.clone_from(&theme.entry);
        seen.theme.replace(Some(theme));
    }
    let (window, view, content) = build(&seen);
    if let Some(connector) = &options.value {
        window.set_monitor(Some(&monitor(connector)?));
    }
    window.present();
    view.load_uri(&page);

    if !pump_until(Duration::from_secs(60), || {
        seen.finished_loads.get() > 0 || seen.quit.get()
    }) {
        return Err(SpikeError::Failure(format!(
            "the panel page did not load within 60 s; failed loads: {:?}",
            seen.failed_loads.borrow()
        )));
    }
    observe("first_load_ms", started.elapsed().as_millis());
    deliver_workspaces(&view, &session);
    // What brings the picture back after a scale change; see the report.
    if let (Ok(cure), Some(surface)) = (std::env::var("GLINT_SPIKE_ON_SCALE"), window.surface()) {
        let (window, view) = (window.clone(), view.clone());
        surface.connect_scale_notify(move |_| match cure.as_str() {
            "reload" => view.reload(),
            "new-process" => {
                view.terminate_web_process();
                view.reload();
            }
            "remap" => {
                window.set_visible(false);
                window.present();
            }
            _ => {
                window.set_child(gtk4::Widget::NONE);
                window.set_child(Some(&view));
            }
        });
    }
    {
        // Polling is good enough for a spike; the product subscribes.
        let view = view.clone();
        let session = session.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            deliver_workspaces(&view, &session);
            glib::ControlFlow::Continue
        });
    }

    let passed = if options.smoke && options.theme.is_some() {
        smoke_theme(&view, &content, &seen, &page)?
    } else if options.smoke {
        smoke(&window, &view, &content, &seen)?
    } else {
        eprintln!("running: use the panel's Quit button or end the process to exit");
        while !seen.quit.get() {
            glib::MainContext::default().iteration(true);
        }
        true
    };
    window.close();
    // Removes the extracted theme.
    seen.theme.take();
    Ok(passed)
}

fn build(seen: &Rc<Seen>) -> (gtk4::Window, WebView, UserContentManager) {
    let context = WebContext::new();
    // Without this the engine treats the scheme as insecure: no secure context,
    // and mixed content rules never apply.
    if let Some(security) = context.security_manager() {
        for scheme in [SCHEME, glint_renderer::SCHEME] {
            security.register_uri_scheme_as_secure(scheme);
            security.register_uri_scheme_as_cors_enabled(scheme);
        }
    }
    context.register_uri_scheme(SCHEME, serve);
    let on_request = seen.clone();
    context.register_uri_scheme(glint_renderer::SCHEME, move |request| {
        serve_theme(&on_request, request);
    });

    let content = UserContentManager::new();
    content.register_script_message_handler("glint", None);
    let on_message = seen.clone();
    content.connect_script_message_received(Some("glint"), move |_, value| {
        receive(&on_message, &value.to_str());
    });
    // A theme gets only the product's violation reporter.
    let scripts: &[_] = if seen.theme.borrow().is_some() {
        &[(VIOLATION_REPORTER, UserScriptInjectionTime::Start)]
    } else {
        &[
            (bundle::BRIDGE_SCRIPT, UserScriptInjectionTime::Start),
            (bundle::WORKSPACES_SCRIPT, UserScriptInjectionTime::End),
        ]
    };
    for (source, time) in scripts {
        content.add_script(&UserScript::new(
            source,
            UserContentInjectedFrames::TopFrame,
            *time,
            &[],
            &[],
        ));
    }

    let view = WebView::builder()
        .web_context(&context)
        .network_session(&NetworkSession::new_ephemeral())
        .user_content_manager(&content)
        .build();
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_enable_developer_extras(false);
        settings.set_allow_modal_dialogs(false);
        settings.set_javascript_can_open_windows_automatically(false);
    }
    view.connect_context_menu(|_, _, _| true);
    let on_policy = seen.clone();
    view.connect_decide_policy(move |_, decision, kind| {
        let url = match kind {
            PolicyDecisionType::Response => decision
                .downcast_ref::<ResponsePolicyDecision>()
                .and_then(|d| d.request())
                .and_then(|r| r.uri()),
            _ => decision
                .downcast_ref::<NavigationPolicyDecision>()
                .and_then(|d| d.navigation_action())
                .and_then(|a| a.request())
                .and_then(|r| r.uri()),
        }
        .map(String::from)
        .unwrap_or_default();
        // The engine does not say whether a navigation is for a frame.
        let kind = match kind {
            PolicyDecisionType::NewWindowAction => RequestKind::NewWindow,
            _ => RequestKind::Navigation,
        };
        if on_policy.allows(kind, &url) {
            decision.use_();
        } else {
            decision.ignore();
        }
        true
    });
    let on_create = seen.clone();
    view.connect_create(move |_, action| {
        let url = action
            .request()
            .and_then(|r| r.uri())
            .map(String::from)
            .unwrap_or_default();
        on_create.allows(RequestKind::NewWindow, &url);
        None
    });
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    let on_load = seen.clone();
    view.connect_load_changed(move |_, event| {
        if event == LoadEvent::Finished {
            on_load.finished_loads.set(on_load.finished_loads.get() + 1);
        }
    });
    let on_failure = seen.clone();
    view.connect_load_failed(move |_, _, url, error| {
        on_failure
            .failed_loads
            .borrow_mut()
            .push(format!("{url}: {error}"));
        false
    });
    let on_termination = seen.clone();
    view.connect_web_process_terminated(move |_, reason| {
        on_termination
            .terminations
            .borrow_mut()
            .push(format!("{reason:?}"));
    });
    view.set_size_request(-1, PANEL_HEIGHT);

    let window = gtk4::Window::new();
    window.init_layer_shell();
    window.set_namespace(Some("glint-spike-panel"));
    window.set_layer(Layer::Top);
    for edge in [Edge::Top, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.auto_exclusive_zone_enable();
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_default_size(-1, PANEL_HEIGHT);
    window.set_child(Some(&view));
    seen.layer_shell.set(window.is_layer_window());
    (window, view, content)
}

/// Answers the bundled origin from memory; anything else on the scheme is 404.
fn serve(request: &URISchemeRequest) {
    let url = request.uri().map(String::from).unwrap_or_default();
    let (status, asset) = match bundle::asset_for_url(&url) {
        Some(asset) => (200, asset),
        None => (
            404,
            bundle::Asset {
                mime: "text/plain",
                body: "",
                csp: Some(bundle::CSP),
            },
        ),
    };
    let body = glib::Bytes::from_static(asset.body.as_bytes());
    let response = URISchemeResponse::new(
        &gio::MemoryInputStream::from_bytes(&body),
        body.len() as i64,
    );
    response.set_status(status, None);
    response.set_content_type(asset.mime);
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    // With `nosniff` the engine judges style sheets by this header, not by the
    // content type set above; without it the page stays unstyled.
    headers.append("Content-Type", asset.mime);
    headers.append("X-Content-Type-Options", "nosniff");
    if let Some(csp) = asset.csp {
        headers.append("Content-Security-Policy", csp);
    }
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}

/// Answers a theme's request the way the product host will: whatever the
/// policy says, headers included.
fn serve_theme(seen: &Seen, request: &URISchemeRequest) {
    let url = request.uri().map(String::from).unwrap_or_default();
    let method = request.http_method().map(String::from).unwrap_or_default();
    let mut theme = seen.theme.borrow_mut();
    let Some(theme) = theme.as_mut() else {
        let mut error = glib::Error::new(gio::IOErrorEnum::NotFound, "no theme is shown");
        return request.finish_error(&mut error);
    };
    let answer = theme.policy.respond(&method, &url);
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    for (name, value) in answer.headers() {
        headers.append(name, value);
    }
    let body = glib::Bytes::from_owned(answer.body);
    let response = URISchemeResponse::new(
        &gio::MemoryInputStream::from_bytes(&body),
        body.len() as i64,
    );
    response.set_status(answer.status.into(), None);
    response.set_content_type(answer.content_type);
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}

fn receive(seen: &Seen, message: &str) {
    if let Some(theme) = seen.theme.borrow_mut().as_mut()
        && theme.policy.observe_message(message)
    {
        return;
    }
    match message {
        "panel-ready" | "toggle-control-center" => {}
        "quit" => seen.quit.set(true),
        _ => {
            if let Some(report) = message.strip_prefix("probes:") {
                *seen.probes.borrow_mut() = serde_json::from_str(report).ok();
            } else if !message.starts_with("csp-violation:") {
                eprintln!("ignored host message of {} bytes", message.len());
            }
        }
    }
}

// ------------------------------------------------------------- session ----

fn session() -> SessionDiscovery {
    let get = |name: &str| std::env::var(name).ok();
    let (kind, wayland, display) = (
        get("XDG_SESSION_TYPE"),
        get("WAYLAND_DISPLAY"),
        get("DISPLAY"),
    );
    let (current, desktop) = (get("XDG_CURRENT_DESKTOP"), get("XDG_SESSION_DESKTOP"));
    let (runtime, hyprland) = (get("XDG_RUNTIME_DIR"), get("HYPRLAND_INSTANCE_SIGNATURE"));
    let (sway, niri) = (get("SWAYSOCK"), get("NIRI_SOCKET"));
    LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: kind.as_deref(),
            wayland_display: wayland.as_deref(),
            display: display.as_deref(),
            xdg_current_desktop: current.as_deref(),
            xdg_session_desktop: desktop.as_deref(),
            xdg_runtime_dir: runtime.as_deref(),
            hyprland_instance_signature: hyprland.as_deref(),
            sway_sock: sway.as_deref(),
            niri_socket: niri.as_deref(),
        },
        WaylandRegistry::NotObserved,
    )
}

/// Workspace names and which one has focus, from the compositor's own socket
/// through the `glint-linux` decoders.
fn workspaces(session: &SessionDiscovery) -> Result<Vec<(String, bool)>, String> {
    if session.compositor == Compositor::Hyprland {
        let directory = format!(
            "{}/hypr/{}",
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
            std::env::var("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_default()
        );
        let snapshot = HyprlandProvider::new(directory)
            .and_then(|provider| provider.snapshot())
            .map_err(|e| format!("{e:?}"))?;
        let active = snapshot
            .monitors
            .iter()
            .find(|m| m.focused)
            .map(|m| m.active_workspace_id);
        return Ok(snapshot
            .workspaces
            .into_iter()
            .map(|w| (w.name, Some(w.id) == active))
            .collect());
    }
    let version = sway_request(7).map_err(|e| e.to_string())?;
    let provider = sway::Provider::detect(session, ProtocolObservation::Message(&version))
        .map_err(|e| format!("{e:?}"))?;
    let reply = sway_request(1).map_err(|e| e.to_string())?;
    let list = provider
        .workspace_snapshot(ProtocolObservation::Message(&reply))
        .map_err(|e| format!("{e:?}"))?;
    Ok(list.into_iter().map(|w| (w.name, w.focused)).collect())
}

/// One i3-ipc round trip; returns the complete reply frame.
fn sway_request(kind: u32) -> std::io::Result<Vec<u8>> {
    let path = std::env::var_os("SWAYSOCK").ok_or(std::io::ErrorKind::NotFound)?;
    let mut socket = UnixStream::connect(path)?;
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut frame = b"i3-ipc".to_vec();
    frame.extend(0u32.to_ne_bytes());
    frame.extend(kind.to_ne_bytes());
    socket.write_all(&frame)?;
    let mut reply = vec![0; 14];
    socket.read_exact(&mut reply)?;
    let length = u32::from_ne_bytes(reply[6..10].try_into().expect("four bytes")) as usize;
    reply.resize(14 + length.min(1 << 20), 0);
    socket.read_exact(&mut reply[14..])?;
    Ok(reply)
}

fn deliver_workspaces(view: &WebView, session: &SessionDiscovery) {
    let list = match workspaces(session) {
        Ok(list) => list,
        Err(error) => {
            eprintln!("workspaces unavailable: {error}");
            Vec::new()
        }
    };
    let list: Vec<Value> = list
        .into_iter()
        .map(|(name, focused)| json!({"name": name, "focused": focused}))
        .collect();
    let message = Value::String(format!("workspaces:{}", Value::Array(list)));
    evaluate(view, &format!("window.glintSpikeDeliver?.({message})"));
}

fn monitor(connector: &str) -> Result<gdk::Monitor, SpikeError> {
    let display =
        gdk::Display::default().ok_or_else(|| SpikeError::Unsupported("no display".to_owned()))?;
    display
        .monitors()
        .iter::<gdk::Monitor>()
        .flatten()
        .find(|m| m.connector().as_deref() == Some(connector))
        .ok_or_else(|| SpikeError::Unsupported(format!("no output named {connector}")))
}

// --------------------------------------------------------------- smoke ----

fn smoke(
    window: &gtk4::Window,
    view: &WebView,
    content: &UserContentManager,
    seen: &Seen,
) -> Result<bool, SpikeError> {
    let mut checks = Checks::default();

    pump(Duration::from_secs(1));
    let monitor = window
        .surface()
        .and_then(|surface| surface.display().monitor_at_surface(&surface));
    observe(
        "window_size",
        format!("{}x{}", window.width(), window.height()),
    );
    observe("exclusive_zone", window.exclusive_zone());
    if let Some(monitor) = &monitor {
        let area = monitor.geometry();
        observe(
            "monitor",
            format!(
                "{} {}x{} logical, scale {}",
                monitor.connector().unwrap_or_default(),
                area.width(),
                area.height(),
                monitor.scale()
            ),
        );
    }
    checks.that("layer_surface", seen.layer_shell.get());
    checks.that("height_44", window.height() == PANEL_HEIGHT);
    checks.that("exclusive_zone_44", window.exclusive_zone() == PANEL_HEIGHT);
    checks.that(
        "spans_the_output",
        monitor.is_some_and(|m| m.geometry().width() == window.width()),
    );
    checks.that("no_keyboard_focus", !window.is_active());

    // 1. The panel page with the CSP header and no other layer.
    let report = probe(view, seen)?;
    observe("probes.csp", &report);
    checks.that("csp_blocks_all", bundle::csp_failures(&report).is_empty());
    checks.that("secure_context", report["secureContext"] == true);
    checks.that("page_styled_and_scripted", bundle::panel_works(&report));

    // 2. A page without a policy, to show what the engine does on its own.
    load(view, seen, "control.html")?;
    observe("probes.no_policy", probe(view, seen)?);

    // 3. The same page with only the content rules.
    let rules = content_rules()?;
    content.add_filter(&rules);
    load(view, seen, "control.html")?;
    let report = probe(view, seen)?;
    observe("probes.content_rules", &report);
    checks.that(
        "content_rules_block_network",
        bundle::content_rule_failures(&report).is_empty(),
    );

    // 4. Navigation attempts from the panel with everything on.
    load(view, seen, "panel.html")?;
    navigations(view, seen, &format!("{ORIGIN}panel.html"), &mut checks);

    observe("memory", memory());

    // 5. The renderer dies: the host must survive, notice and recover.
    view.terminate_web_process();
    let noticed = pump_until(Duration::from_secs(10), || {
        !seen.terminations.borrow().is_empty()
    });
    observe("terminations", format!("{:?}", seen.terminations.borrow()));
    let restarted = Instant::now();
    load(view, seen, "panel.html")?;
    observe(
        "reload_after_termination_ms",
        restarted.elapsed().as_millis(),
    );
    checks.that("renderer_loss_noticed_and_recovered", noticed);

    Ok(checks.finish())
}

/// The same probes against a theme package under `glint-renderer`.
fn smoke_theme(
    view: &WebView,
    content: &UserContentManager,
    seen: &Seen,
    page: &str,
) -> Result<bool, SpikeError> {
    let mut checks = Checks::default();
    pump(Duration::from_secs(1));
    let report = probe(view, seen)?;
    observe("probes.theme", &report);
    checks.that(
        "theme_shown",
        report["page"]["text"]
            .as_str()
            .is_some_and(|t| !t.is_empty()),
    );
    checks.that(
        "own_origin",
        report["origin"]
            .as_str()
            .is_some_and(|o| page.starts_with(&format!("{o}/"))),
    );
    checks.that("csp_blocks_all", bundle::csp_failures(&report).is_empty());
    content.add_filter(&content_rules()?);
    navigations(view, seen, page, &mut checks);
    if let Some(theme) = seen.theme.borrow().as_ref() {
        observe("theme_refusals", theme.refusals());
        checks.that("refusals_logged", theme.missing_refusals().is_empty());
    }
    Ok(checks.finish())
}

/// Tries to leave `page` in every way of [`NAVIGATIONS`].
fn navigations(view: &WebView, seen: &Seen, page: &str, checks: &mut Checks) {
    for (name, script) in NAVIGATIONS {
        seen.blocked.borrow_mut().clear();
        let failed = seen.failed_loads.borrow().len();
        evaluate(view, script);
        pump(Duration::from_millis(700));
        let stayed = view.uri().is_some_and(|uri| uri == page);
        observe(
            &format!("navigation.{name}"),
            format!(
                "stayed={stayed} host_refused={:?} engine_refused={:?}",
                seen.blocked.borrow(),
                &seen.failed_loads.borrow()[failed..]
            ),
        );
        checks.that(&format!("navigation.{name}"), stayed);
    }
}

fn load(view: &WebView, seen: &Seen, page: &str) -> Result<(), SpikeError> {
    let before = seen.finished_loads.get();
    view.load_uri(&format!("{ORIGIN}{page}"));
    if pump_until(Duration::from_secs(30), || {
        seen.finished_loads.get() > before
    }) {
        pump(Duration::from_millis(200));
        return Ok(());
    }
    Err(SpikeError::Failure(format!(
        "{page} did not load: {:?}",
        seen.failed_loads.borrow()
    )))
}

fn probe(view: &WebView, seen: &Seen) -> Result<Value, SpikeError> {
    seen.probes.borrow_mut().take();
    evaluate(view, bundle::PROBE_SCRIPT);
    if !pump_until(Duration::from_secs(60), || seen.probes.borrow().is_some()) {
        return Err(SpikeError::Failure(
            "the page probes did not report within 60 s".to_owned(),
        ));
    }
    observe(
        "refused_by_host_during_probes",
        format!("{:?}", seen.blocked.take()),
    );
    Ok(seen.probes.borrow_mut().take().unwrap_or_default())
}

fn content_rules() -> Result<webkit6::UserContentFilter, SpikeError> {
    let directory = std::env::temp_dir().join(format!("glint-spike-rules-{}", std::process::id()));
    let store = UserContentFilterStore::new(&directory.to_string_lossy());
    let source = glib::Bytes::from_static(bundle::CONTENT_RULES.as_bytes());
    let rules = glib::MainContext::default()
        .block_on(store.save_future("glint-spike", &source))
        .map_err(|e| SpikeError::Failure(format!("content rules: {e}")));
    let _ = fs::remove_dir_all(directory);
    rules
}

fn evaluate(view: &WebView, script: &str) {
    view.evaluate_javascript(script, None, None, gio::Cancellable::NONE, |result| {
        if let Err(error) = result {
            // A script that returns a promise or a window has no JSON value.
            eprintln!("script result: {error}");
        }
    });
}

fn pump(time: Duration) {
    pump_until(time, || false);
}

fn pump_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let context = glib::MainContext::default();
    let tick = glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
    let deadline = Instant::now() + limit;
    let finished = loop {
        if done() {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        context.iteration(true);
    };
    tick.remove();
    finished
}

/// Resident and proportional set size of this process and its descendants.
fn memory() -> String {
    let mut parents = BTreeMap::new();
    let mut names = BTreeMap::new();
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let parent = stat[close + 1..]
            .split_whitespace()
            .nth(1)
            .and_then(|p| p.parse::<u32>().ok());
        parents.insert(pid, parent.unwrap_or(0));
        names.insert(pid, stat[open + 1..close].to_owned());
    }
    let own = std::process::id();
    let mut lines = Vec::new();
    for (&pid, name) in &names {
        let mut ancestor = pid;
        while ancestor != own && ancestor > 1 {
            ancestor = parents.get(&ancestor).copied().unwrap_or(0);
        }
        if ancestor != own {
            continue;
        }
        let field = |file: &str, key: &str| {
            fs::read_to_string(format!("/proc/{pid}/{file}"))
                .ok()
                .and_then(|text| {
                    let line = text.lines().find(|l| l.starts_with(key))?;
                    line.split_whitespace().nth(1)?.parse::<u64>().ok()
                })
        };
        let kib = |value: Option<u64>| {
            value.map_or_else(|| "?".to_owned(), |v| format!("{:.1}", v as f64 / 1024.0))
        };
        lines.push(format!(
            "{name} rss={} pss={}",
            kib(field("status", "VmRSS:")),
            kib(field("smaps_rollup", "Pss:"))
        ));
    }
    format!("MiB: {}", lines.join("; "))
}

fn observe(name: &str, value: impl fmt::Display) {
    println!("smoke.{name} = {value}");
}
