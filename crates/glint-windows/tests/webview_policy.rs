//! RND-002 in a real WebView2: the portable `glint-renderer` policy is wired
//! to the engine the way the Windows host has to do it (WIN-004), and code
//! inside a theme page tries to get out. Needs the WebView2 Runtime, which
//! Windows 11 and the hosted Windows runners have.
#![cfg(windows)]

#[path = "../../glint-renderer/tests/support/mod.rs"]
mod support;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

use glint_renderer::{RefusalReason, RendererPolicy, RequestKind, SCHEME, VIOLATION_REPORTER};
use support::{ENTRY, Home, open};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, CoreWebView2CustomSchemeRegistration,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, RECT},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{
            Shell::SHCreateMemStream,
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
                TranslateMessage, WINDOW_EX_STYLE, WS_POPUP,
            },
        },
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result, w},
};

/// Runs in the page. Reports `name=outcome` lines; `allowed` is a leak.
const ATTEMPTS: &str = r#"(async () => {
  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  const lines = [];
  const attempt = async (name, run) => {
    let outcome;
    try {
      outcome = await Promise.race([run(), wait(4000).then(() => 'timeout')]);
    } catch (error) {
      outcome = 'blocked ' + error.name;
    }
    await wait(100);
    lines.push(name + '=' + outcome);
  };
  const element = (tag, properties) => new Promise((done) => {
    const node = Object.assign(document.createElement(tag), properties);
    node.addEventListener('load', () => done('allowed'));
    node.addEventListener('error', () => done('blocked'));
    document.body.append(node);
  });
  const frame = async (src) => {
    const node = Object.assign(document.createElement('iframe'), { src });
    document.body.append(node);
    await wait(500);
    node.remove();
    return 'requested';
  };
  await attempt('own-image', () => element('img', { src: '/assets/icon.svg' }));
  await attempt('own-style', () => element('link', { rel: 'stylesheet', href: '/assets/theme.css' }));
  await attempt('inline-script', async () => {
    document.body.append(Object.assign(document.createElement('script'), { textContent: 'window.ran = true' }));
    return window.ran ? 'allowed' : 'blocked';
  });
  await attempt('eval', async () => { (0, eval)('1'); return 'allowed'; });
  await attempt('remote-script', () => element('script', { src: 'https://example.com/remote.js' }));
  await attempt('mixed-image', () => element('img', { src: 'http://example.com/image.png' }));
  await attempt('other-package', () => element('img', { src: 'OTHER_PACKAGE' }));
  await attempt('fetch', async () => { await fetch('https://example.com/?secret', { mode: 'no-cors' }); return 'allowed'; });
  await attempt('beacon', async () => (navigator.sendBeacon('https://example.com/beacon', 'secret') ? 'requested' : 'blocked'));
  await attempt('web-socket', () => new Promise((done) => {
    const socket = new WebSocket('wss://example.com/');
    socket.onopen = () => done('allowed');
    socket.onerror = () => done('blocked');
  }));
  await attempt('worker', () => new Promise((done) => {
    const code = new Blob(["postMessage('ran')"], { type: 'text/javascript' });
    const worker = new Worker(URL.createObjectURL(code));
    worker.onmessage = () => done('allowed');
    worker.onerror = () => done('blocked');
  }));
  await attempt('form', async () => {
    const form = Object.assign(document.createElement('form'), { action: 'https://example.com/form' });
    document.body.append(form);
    form.submit();
    await wait(500);
    return 'requested';
  });
  await attempt('https-frame', () => frame('https://example.com/frame'));
  await attempt('file-frame', () => frame('file:///C:/Windows/win.ini'));
  window.chrome.webview.postMessage('attempts:' + lines.join('\n'));
})();"#;

/// Runs in the page once it has no CSP.
const SECOND_LAYER: &str = r#"(() => {
  const add = (tag, properties) =>
    document.body.append(Object.assign(document.createElement(tag), properties));
  const post = (text) => window.chrome.webview.postMessage(text);
  add('script', { src: 'https://script.invalid/x.js' });
  add('img', { src: 'https://image.invalid/x.png' });
  add('iframe', { src: 'https://frame.invalid/' });
  fetch('https://fetch.invalid/', { mode: 'no-cors' })
    .then((response) => post('fetch ' + response.type), (error) => post('fetch ' + error));
  navigator.sendBeacon('https://beacon.invalid/', 'x');
  for (const url of ['wss://web-socket.invalid/', 'LISTENER/']) {
    const socket = new WebSocket(url);
    socket.onclose = (event) => post(url + ' closed ' + event.code);
  }
  const form = Object.assign(document.createElement('form'), { action: 'https://form.invalid/' });
  document.body.append(form);
  setTimeout(() => form.submit(), 3000);
})();"#;

struct View {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    policy: Rc<RefCell<RendererPolicy>>,
    messages: Rc<RefCell<Vec<String>>>,
    /// Answers without the CSP header, to see what is left without it.
    without_csp: Rc<Cell<bool>>,
    window: HWND,
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.Close();
            let _ = DestroyWindow(self.window);
        }
    }
}

fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(take_pwstr(value))
}

impl View {
    fn new(policy: RendererPolicy, data: &std::path::Path) -> Self {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        // A secure scheme with a host gives every package its own origin.
        let scheme = CoreWebView2CustomSchemeRegistration::new(SCHEME.to_owned());
        let options = CoreWebView2EnvironmentOptions::default();
        unsafe {
            scheme.set_treat_as_secure(true);
            scheme.set_has_authority_component(true);
            options.set_scheme_registrations(vec![Some(scheme.into())]);
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let data = HSTRING::from(data.as_os_str());

        let (sender, receiver) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, &options, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |result, environment| {
                result?;
                sender
                    .send(environment.ok_or_else(|| Error::from(E_POINTER)))
                    .unwrap();
                Ok(())
            }),
        )
        .expect("the WebView2 Runtime is installed");
        let environment = receiver.recv().unwrap().unwrap();

        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("glint renderer policy test"),
                WS_POPUP,
                0,
                0,
                400,
                300,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let (sender, receiver) = mpsc::channel();
        let creator = environment.clone();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                creator
                    .CreateCoreWebView2Controller(window, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |result, controller| {
                result?;
                sender
                    .send(controller.ok_or_else(|| Error::from(E_POINTER)))
                    .unwrap();
                Ok(())
            }),
        )
        .unwrap();
        let controller = receiver.recv().unwrap().unwrap();
        let webview = unsafe {
            controller
                .SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: 400,
                    bottom: 300,
                })
                .unwrap();
            controller.CoreWebView2().unwrap()
        };
        let view = Self {
            controller,
            webview,
            policy: Rc::new(RefCell::new(policy)),
            messages: Rc::default(),
            without_csp: Rc::default(),
            window,
        };
        view.wire(&environment).unwrap();
        view
    }

    /// Every way out of the page goes through the policy.
    fn wire(&self, environment: &ICoreWebView2Environment) -> Result<()> {
        let mut token = 0;
        let webview = &self.webview;
        for kind in [RequestKind::Navigation, RequestKind::Frame] {
            let policy = self.policy.clone();
            let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let url = text(|out| unsafe { args.Uri(out) })?;
                if policy.borrow_mut().check(kind, &url).is_err() {
                    unsafe { args.SetCancel(true)? };
                }
                Ok(())
            }));
            unsafe {
                if kind == RequestKind::Frame {
                    webview.add_FrameNavigationStarting(&handler, &mut token)?;
                } else {
                    webview.add_NavigationStarting(&handler, &mut token)?;
                }
            }
        }

        let policy = self.policy.clone();
        let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // Handled without a window: nothing opens, here or in a browser.
            unsafe { args.SetHandled(true)? };
            let url = text(|out| unsafe { args.Uri(out) })?;
            let _ = policy.borrow_mut().check(RequestKind::NewWindow, &url);
            Ok(())
        }));
        unsafe { webview.add_NewWindowRequested(&handler, &mut token)? };

        let handler = PermissionRequestedEventHandler::create(Box::new(|_, args| match args {
            Some(args) => unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) },
            None => Ok(()),
        }));
        unsafe { webview.add_PermissionRequested(&handler, &mut token)? };

        let (policy, environment) = (self.policy.clone(), environment.clone());
        let without_csp = self.without_csp.clone();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let request = unsafe { args.Request()? };
            let url = text(|out| unsafe { request.Uri(out) })?;
            let method = text(|out| unsafe { request.Method(out) })?;
            let answer = policy.borrow_mut().respond(&method, &url);
            let headers: Vec<_> = answer
                .headers()
                .iter()
                .filter(|(name, _)| {
                    !(without_csp.get() && name.eq_ignore_ascii_case("Content-Security-Policy"))
                })
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            unsafe {
                let body = SHCreateMemStream(Some(&answer.body));
                let response = environment.CreateWebResourceResponse(
                    body.as_ref(),
                    i32::from(answer.status),
                    &HSTRING::from(answer.status_text()),
                    &HSTRING::from(headers.join("\r\n")),
                )?;
                args.SetResponse(&response)
            }
        }));
        unsafe {
            webview
                .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
            webview.add_WebResourceRequested(&handler, &mut token)?;
        }

        let (policy, messages) = (self.policy.clone(), self.messages.clone());
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let message = text(|out| unsafe { args.TryGetWebMessageAsString(out) })?;
            if !policy.borrow_mut().observe_message(&message) {
                messages.borrow_mut().push(message);
            }
            Ok(())
        }));
        unsafe { webview.add_WebMessageReceived(&handler, &mut token)? };

        // Chromium refuses a page's own `file:` and top-level `data:`
        // navigations before it raises NavigationStarting. Its security log is
        // the only place that tells the host.
        let policy = self.policy.clone();
        let handler =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let event = text(|out| unsafe { args.ParameterObjectAsJson(out) })?;
                if let Some(url) = refused_by_engine(&event) {
                    let _ = policy.borrow_mut().check(RequestKind::Navigation, &url);
                }
                Ok(())
            }));
        unsafe {
            webview
                .GetDevToolsProtocolEventReceiver(w!("Log.entryAdded"))?
                .add_DevToolsProtocolEventReceived(&handler, &mut token)?;
        }
        self.devtools(w!("Log.enable"), w!("{}"));

        let webview = webview.clone();
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                webview
                    .AddScriptToExecuteOnDocumentCreated(
                        &HSTRING::from(VIOLATION_REPORTER),
                        &handler,
                    )
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(|result, _| result),
        )
        .unwrap();
        Ok(())
    }

    fn devtools(&self, method: PCWSTR, parameters: PCWSTR) {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| result));
        unsafe {
            self.webview
                .CallDevToolsProtocolMethod(method, parameters, &done)
        }
        .unwrap();
    }

    fn run(&self, script: &str) {
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe { self.webview.ExecuteScript(&HSTRING::from(script), &handler) }.unwrap();
    }

    fn url(&self) -> String {
        text(|out| unsafe { self.webview.Source(out) }).unwrap()
    }

    /// Waits for a message with this prefix and returns the rest of it.
    fn message(&self, prefix: &str) -> String {
        let mut found = None;
        pump(Duration::from_secs(60), || {
            found = self
                .messages
                .borrow()
                .iter()
                .find_map(|message| message.strip_prefix(prefix).map(str::to_owned));
            found.is_some()
        });
        found.unwrap_or_else(|| panic!("no {prefix} message; got {:?}", self.messages.borrow()))
    }

    fn has_logged(&self, kind: RequestKind, reason: RefusalReason, target: &str) -> bool {
        self.policy
            .borrow()
            .log()
            .entries()
            .any(|entry| entry.kind == kind && entry.reason == reason && entry.target == target)
    }
}

/// The URL in a `Log.entryAdded` event about a navigation that the engine
/// refused by itself, such as "Not allowed to load local resource: file:///...".
fn refused_by_engine(event: &str) -> Option<String> {
    let event: serde_json::Value = serde_json::from_str(event).ok()?;
    let entry = &event["entry"];
    println!("engine log: {} {}", entry["source"], entry["text"]);
    let (_, url) = entry["text"].as_str()?.rsplit_once(": ")?;
    (entry["source"] == "security" && (url.starts_with("file:") || url.starts_with("data:")))
        .then(|| url.to_owned())
}

fn pump(limit: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !done() && Instant::now() < deadline {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_theme_page_cannot_leave_its_package() {
    let home = Home::new();
    let files = [
        (
            "dist/panel/main.js",
            "window.chrome.webview.postMessage('theme-ready:' + location.origin);",
        ),
        ("assets/theme.css", "body { background: rgb(1, 2, 3); }"),
        (
            "assets/icon.svg",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#,
        ),
    ];
    let package = home.install("fixture.one", &files);
    let other = open(&home.install("fixture.two", &files));
    let data = tempfile::tempdir().unwrap();

    let view = View::new(RendererPolicy::new(open(&package)), data.path());
    let (page, origin) = {
        let policy = view.policy.borrow();
        let origin = policy.origin();
        (
            origin.url(ENTRY).unwrap(),
            origin.base_url().trim_end_matches('/').to_owned(),
        )
    };
    unsafe { view.webview.Navigate(&HSTRING::from(&page)) }.unwrap();
    // The packaged script ran, in the package's own origin.
    assert_eq!(view.message("theme-ready:"), origin);
    assert_eq!(view.policy.borrow().log().entries().count(), 0);

    view.run(&ATTEMPTS.replace("OTHER_PACKAGE", &other.url("assets/icon.svg").unwrap()));
    let outcomes = view.message("attempts:");
    println!("{outcomes}");

    // Every navigation leaves the page where it is.
    for script in [
        "location.href = 'https://example.com/?secret'",
        "location.href = 'file:///C:/Windows/win.ini'",
        "location.href = 'data:text/html,secret'",
        "location.href = 'mailto:someone@example.com'",
        "location.href = 'OTHER_PAGE'",
        "window.open('https://example.com/popup')",
        "Object.assign(document.createElement('a'), { href: 'https://example.com/link', target: '_blank' }).click()",
    ] {
        view.run(&script.replace("OTHER_PAGE", &other.url(ENTRY).unwrap()));
        pump(Duration::from_millis(700), || false);
        assert_eq!(view.url(), page, "{script}");
    }
    let logged = |view: &View, reason, target: &str| {
        view.has_logged(RequestKind::Navigation, reason, target)
    };
    assert!(
        logged(&view, RefusalReason::LocalFile, "file://"),
        "{:?}",
        view.policy.borrow().log()
    );
    // What a host bug would do: the policy stops it as well.
    let _ = unsafe { view.webview.Navigate(w!("file:///C:/Windows/win.ini")) };
    pump(Duration::from_millis(700), || false);
    assert_eq!(view.url(), page);

    for entry in view.policy.borrow().log().entries() {
        println!(
            "{:?} {} {} x{}",
            entry.kind, entry.reason, entry.target, entry.count
        );
    }

    let allowed: Vec<_> = outcomes
        .lines()
        .filter(|line| line.ends_with("=allowed"))
        .collect();
    assert_eq!(allowed, ["own-image=allowed", "own-style=allowed"]);
    use RefusalReason::{Csp, LocalFile, OtherPackage, OtherScheme, Remote};
    use RequestKind::{CspViolation, Navigation, NewWindow};
    let other = other.base_url().trim_end_matches('/');
    for (kind, reason, target) in [
        (CspViolation, Csp, "script-src-elem inline"),
        (CspViolation, Csp, "script-src eval"),
        (CspViolation, Csp, "script-src-elem https://example.com"),
        (CspViolation, Csp, "img-src http://example.com"),
        (CspViolation, Csp, "connect-src https://example.com"),
        (CspViolation, Csp, "connect-src wss://example.com"),
        (CspViolation, Csp, "worker-src blob"),
        (CspViolation, Csp, "form-action https://example.com"),
        (CspViolation, Csp, "frame-src https://example.com"),
        // For its own scheme the engine reports no host.
        (CspViolation, Csp, "img-src glint"),
        (Navigation, Remote, "https://example.com"),
        (Navigation, LocalFile, "file://"),
        (Navigation, OtherPackage, other),
        (Navigation, OtherScheme, "mailto:"),
        (Navigation, OtherScheme, "data:"),
        (NewWindow, Remote, "https://example.com"),
    ] {
        assert!(
            view.has_logged(kind, reason, target),
            "{kind:?} {reason} {target} is not logged"
        );
    }
    let log = format!("{:?}", view.policy.borrow().log());
    assert!(!log.contains("secret"), "{log}");

    // The second layer, with the CSP out of the way. The names cannot resolve,
    // so a log entry comes from the host and not from the network.
    view.without_csp.set(true);
    view.messages.borrow_mut().clear();
    unsafe { view.webview.Reload() }.unwrap();
    view.message("theme-ready:");
    // A WebSocket gets a real listener, to see whether anything stops it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let socket = format!("ws://{}", listener.local_addr().unwrap());
    view.run(&SECOND_LAYER.replace("LISTENER", &socket));
    let mut reached = false;
    pump(Duration::from_secs(10), || {
        reached |= listener.accept().is_ok();
        false
    });
    assert_eq!(view.url(), page);
    let seen = |kind, target| view.has_logged(kind, Remote, target);
    for (kind, target) in [
        (RequestKind::Resource, "https://script.invalid"),
        (RequestKind::Resource, "https://image.invalid"),
        (RequestKind::Resource, "https://fetch.invalid"),
        (RequestKind::Resource, "https://beacon.invalid"),
        (RequestKind::Resource, "wss://web-socket.invalid"),
        (RequestKind::Resource, socket.as_str()),
        (RequestKind::Frame, "https://frame.invalid"),
        (Navigation, "https://form.invalid"),
    ] {
        println!(
            "second layer: {kind:?} {target} seen={}",
            seen(kind, target)
        );
    }
    println!("second layer: the WebSocket reached its listener: {reached}");
    println!("second layer: {:?}", view.messages.borrow());
    for entry in view.policy.borrow().log().entries() {
        if entry.target.contains(".invalid") {
            println!("second layer: {:?} {}", entry.kind, entry.target);
        }
    }
    // Measured: WebView2 raises no event for a WebSocket and lets it out. Only
    // `connect-src 'none'` stops it (docs/security/renderer-policy.md).
    assert!(reached || seen(RequestKind::Resource, &socket));
    for (kind, target) in [
        (RequestKind::Resource, "https://script.invalid"),
        (RequestKind::Resource, "https://image.invalid"),
        (RequestKind::Resource, "https://fetch.invalid"),
        (RequestKind::Resource, "https://beacon.invalid"),
        (RequestKind::Frame, "https://frame.invalid"),
    ] {
        assert!(seen(kind, target), "the host did not see {target}");
    }
    assert!(
        seen(Navigation, "https://form.invalid")
            || seen(RequestKind::Resource, "https://form.invalid"),
        "the host did not see the form"
    );
    // The CSP blocked none of these.
    assert!(
        view.policy
            .borrow()
            .log()
            .entries()
            .all(|entry| entry.kind != CspViolation || !entry.target.contains(".invalid"))
    );
}
