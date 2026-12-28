//! A real WebView2, wired to the portable policy the way the Windows host has to
//! do it (WIN-004). Shared by the suites in this folder.

#![allow(dead_code)]

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

use glint_renderer::{RefusalReason, RendererPolicy, RequestKind, SCHEME, VIOLATION_REPORTER};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, CoreWebView2CustomSchemeRegistration,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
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
    core::{Error, HSTRING, Interface, PCWSTR, PWSTR, Result, w},
};

/// Answers what a page asks the bridge.
pub type Answer = Rc<dyn Fn(&str) -> Option<String>>;

/// What a host adds to the policy.
#[derive(Default)]
pub struct Setup {
    /// `AdditionalBrowserArguments`.
    pub arguments: String,
    /// Run in every document before the theme.
    pub scripts: Vec<String>,
    /// Gets every text that is not a report.
    pub bridge: Option<Answer>,
    /// Where files go when the host lets a page save them, as one does that
    /// knows of no downloads.
    pub saves_files_in: Option<PathBuf>,
}

pub struct View {
    pub controller: ICoreWebView2Controller,
    pub webview: ICoreWebView2,
    pub policy: Rc<RefCell<RendererPolicy>>,
    pub messages: Rc<RefCell<Vec<String>>>,
    /// Answers without the CSP header, to see what is left without it.
    pub without_csp: Rc<Cell<bool>>,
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
    pub fn new(policy: RendererPolicy, data: &std::path::Path, setup: Setup) -> Self {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        // A secure scheme with a host gives every package its own origin.
        let scheme = CoreWebView2CustomSchemeRegistration::new(SCHEME.to_owned());
        let options = CoreWebView2EnvironmentOptions::default();
        unsafe {
            scheme.set_treat_as_secure(true);
            scheme.set_has_authority_component(true);
            options.set_scheme_registrations(vec![Some(scheme.into())]);
            if !setup.arguments.is_empty() {
                options.set_additional_browser_arguments(setup.arguments);
            }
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
        view.wire(&environment, setup.bridge).unwrap();
        view.wire_downloads(setup.saves_files_in).unwrap();
        view.inject(VIOLATION_REPORTER);
        for script in &setup.scripts {
            view.inject(script);
        }
        view
    }

    /// Every way out of the page goes through the policy.
    fn wire(&self, environment: &ICoreWebView2Environment, bridge: Option<Answer>) -> Result<()> {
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
        let page = webview.clone();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let message = text(|out| unsafe { args.TryGetWebMessageAsString(out) })?;
            if policy.borrow_mut().observe_message(&message) {
                return Ok(());
            }
            if let Some(answer) = bridge.as_ref().and_then(|bridge| bridge(&message)) {
                return unsafe { page.PostWebMessageAsString(&HSTRING::from(answer)) };
            }
            messages.borrow_mut().push(message);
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

        Ok(())
    }

    fn wire_downloads(&self, saves_files_in: Option<PathBuf>) -> Result<()> {
        if let Some(folder) = saves_files_in {
            let webview: ICoreWebView2_13 = self.webview.cast()?;
            let folder = HSTRING::from(folder.as_os_str());
            return unsafe { webview.Profile()?.SetDefaultDownloadFolderPath(&folder) };
        }
        let policy = self.policy.clone();
        let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let url = unsafe {
                args.SetCancel(true)?;
                args.SetHandled(true)?;
                let download = args.DownloadOperation()?;
                text(|out| download.Uri(out))?
            };
            let _ = policy.borrow_mut().check(RequestKind::Download, &url);
            Ok(())
        }));
        let mut token = 0;
        unsafe {
            self.webview
                .cast::<ICoreWebView2_4>()?
                .add_DownloadStarting(&handler, &mut token)
        }
    }

    fn inject(&self, script: &str) {
        let (webview, script) = (self.webview.clone(), HSTRING::from(script));
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                webview
                    .AddScriptToExecuteOnDocumentCreated(&script, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(|result, _| result),
        )
        .unwrap();
    }

    /// Loads a page of the package and waits until its script ran.
    pub fn load(&self, entry: &str) -> String {
        let page = self.policy.borrow().origin().url(entry).unwrap();
        unsafe { self.webview.Navigate(&HSTRING::from(&page)) }.unwrap();
        self.message("theme-ready");
        page
    }

    fn devtools(&self, method: PCWSTR, parameters: PCWSTR) {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| result));
        unsafe {
            self.webview
                .CallDevToolsProtocolMethod(method, parameters, &done)
        }
        .unwrap();
    }

    /// Posts a text to the page, as the bridge does by itself.
    pub fn tell(&self, text: &str) {
        unsafe { self.webview.PostWebMessageAsString(&HSTRING::from(text)) }.unwrap();
    }

    pub fn run(&self, script: &str) {
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe { self.webview.ExecuteScript(&HSTRING::from(script), &handler) }.unwrap();
    }

    pub fn url(&self) -> String {
        text(|out| unsafe { self.webview.Source(out) }).unwrap()
    }

    /// Waits for a message with this prefix and returns the rest of it.
    pub fn message(&self, prefix: &str) -> String {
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

    pub fn has_logged(&self, kind: RequestKind, reason: RefusalReason, target: &str) -> bool {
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

pub fn pump(limit: Duration, mut done: impl FnMut() -> bool) {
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
