//! WebView2 in a surface's window (WIN-004). The policy of `glint-renderer`
//! decides; this carries out what it says.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use glint_renderer::bridge::MAX_REQUEST;
use glint_renderer::{
    Engine, RendererPolicy, RequestKind, SCHEME, VIOLATION_REPORTER, WEBRTC_REMOVER, new_document,
    webview2_arguments,
};
use glint_surfaces::{BackendError, BackendErrorKind};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_COLOR, COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, CreateCoreWebView2EnvironmentWithOptions,
    GetAvailableCoreWebView2BrowserVersionString, ICoreWebView2, ICoreWebView2_4,
    ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Controller4,
    ICoreWebView2Environment, ICoreWebView2EnvironmentOptions, ICoreWebView2Settings3,
    ICoreWebView2Settings4,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CoreWebView2CustomSchemeRegistration, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DownloadStartingEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w};

use super::appbar::to_win;
use super::ui::{Ui, Window};

/// The engine that shows the pages of all windows, or how far it is.
#[derive(Default)]
pub(super) enum EngineState {
    #[default]
    Stopped,
    /// These windows wait for it.
    Starting(Vec<Weak<Window>>),
    Running(ICoreWebView2Environment),
}

/// What shows the page of one window.
#[derive(Default)]
pub(super) enum View {
    #[default]
    None,
    Starting,
    Running {
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
        /// The host script of the document that is loaded.
        script: Option<String>,
    },
}

/// The version of the installed WebView2 Runtime.
///
/// # Errors
///
/// `unavailable`, with where to get it.
pub(crate) fn runtime_version() -> std::result::Result<String, BackendError> {
    text(|out| {
        // SAFETY: no folder means the installed runtime; one out-pointer.
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), out) }
    })
    .ok()
    .filter(|version| !version.is_empty())
    .ok_or_else(|| {
        let engine = Engine::WebView2;
        BackendError::new(
            BackendErrorKind::Unavailable,
            format!(
                "the {} is not installed; get the Evergreen installer from \
                 https://developer.microsoft.com/microsoft-edge/webview2/",
                engine.name()
            ),
        )
    })
}

fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(take_pwstr(value))
}

/// Gives the window a view as soon as the engine runs, and starts the engine
/// when it does not.
pub(super) fn start(ui: &Rc<Ui>, window: &Rc<Window>) {
    window.view.replace(View::Starting);
    let environment = match &mut *ui.engine.borrow_mut() {
        EngineState::Running(environment) => Some(environment.clone()),
        EngineState::Starting(waiting) => {
            waiting.push(Rc::downgrade(window));
            return;
        }
        state @ EngineState::Stopped => {
            *state = EngineState::Starting(vec![Rc::downgrade(window)]);
            None
        }
    };
    let started = match environment {
        Some(environment) => start_view(ui, window, &environment),
        None => start_engine(ui),
    };
    if let Err(error) = started {
        failed_to_start(ui, &error);
        window.lost(ui, &format!("WebView2 did not start: {error}"));
    }
}

fn failed_to_start(ui: &Rc<Ui>, error: &windows::core::Error) {
    let state = ui.engine.take();
    match state {
        EngineState::Starting(waiting) => {
            for window in waiting.iter().filter_map(Weak::upgrade) {
                window.lost(ui, &format!("WebView2 did not start: {error}"));
            }
        }
        running => {
            ui.engine.replace(running);
        }
    }
}

fn start_engine(ui: &Rc<Ui>) -> Result<()> {
    // A secure scheme with a host gives every package its own origin.
    let scheme = CoreWebView2CustomSchemeRegistration::new(SCHEME.to_owned());
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: sets fields of an object that nobody uses yet.
    unsafe {
        scheme.set_treat_as_secure(true);
        scheme.set_has_authority_component(true);
        options.set_scheme_registrations(vec![Some(scheme.into())]);
        options.set_additional_browser_arguments(webview2_arguments(&[]));
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let data = HSTRING::from(ui.data.as_os_str());
    let owner = Rc::downgrade(ui);
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let Some(ui) = owner.upgrade() else {
                return Ok(());
            };
            let environment = match (result, environment) {
                (Ok(()), Some(environment)) => environment,
                (result, _) => {
                    let error = result.err().unwrap_or_else(windows::core::Error::empty);
                    failed_to_start(&ui, &error);
                    return Ok(());
                }
            };
            let state = ui.engine.replace(EngineState::Running(environment.clone()));
            if let EngineState::Starting(waiting) = state {
                for window in waiting.iter().filter_map(Weak::upgrade) {
                    if let Err(error) = start_view(&ui, &window, &environment) {
                        window.lost(&ui, &format!("WebView2 did not start: {error}"));
                    }
                }
            }
            Ok(())
        },
    ));
    // SAFETY: called on the window thread, which has a message loop; the texts
    // outlive the call.
    unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, &options, &handler) }
}

fn start_view(
    ui: &Rc<Ui>,
    window: &Rc<Window>,
    environment: &ICoreWebView2Environment,
) -> Result<()> {
    let (owner, target) = (Rc::downgrade(ui), Rc::downgrade(window));
    let engine = environment.clone();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            let (Some(ui), Some(window)) = (owner.upgrade(), target.upgrade()) else {
                if let Some(controller) = controller {
                    // SAFETY: nobody else has it.
                    let _ = unsafe { controller.Close() };
                }
                return Ok(());
            };
            let ready = result.and_then(|()| {
                let controller = controller.ok_or_else(windows::core::Error::empty)?;
                set_up(&ui, &window, &engine, controller)
            });
            if let Err(error) = ready {
                window.lost(&ui, &format!("WebView2 did not start: {error}"));
            }
            Ok(())
        },
    ));
    // SAFETY: the window belongs to this thread.
    unsafe { environment.CreateCoreWebView2Controller(window.handle, &handler) }
}

fn set_up(
    ui: &Rc<Ui>,
    window: &Rc<Window>,
    environment: &ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
) -> Result<()> {
    // SAFETY: a new controller of this thread. A file dropped on the page would
    // tell the theme what is in it.
    let webview = unsafe {
        controller
            .cast::<ICoreWebView2Controller4>()?
            .SetAllowExternalDrop(false)?;
        controller.CoreWebView2()?
    };
    configure(&webview)?;
    let (r, g, b) = window.ground;
    if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
        let ground = COREWEBVIEW2_COLOR {
            A: 255,
            R: r,
            G: g,
            B: b,
        };
        // SAFETY: as above.
        unsafe { controller.SetDefaultBackgroundColor(ground)? };
    }
    guard(window, environment, &webview)?;
    listen(ui, window, &controller, &webview)?;
    let ignore =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
    for script in [WEBRTC_REMOVER, VIOLATION_REPORTER] {
        // SAFETY: as above.
        unsafe {
            webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &ignore)?;
        }
    }
    window.view.replace(View::Running {
        controller,
        webview,
        script: None,
    });
    window.fit();
    if window.script.borrow().is_some() {
        load(ui, window);
    }
    // SAFETY: only reads which window is in front.
    if unsafe { GetForegroundWindow() } == window.handle {
        window.focus_page();
    }
    Ok(())
}

fn configure(webview: &ICoreWebView2) -> Result<()> {
    // SAFETY: settings of a view that has loaded nothing yet.
    unsafe {
        let settings = webview.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        settings.SetIsWebMessageEnabled(true)?;
        settings
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)?;
        let forms = settings.cast::<ICoreWebView2Settings4>()?;
        forms.SetIsPasswordAutosaveEnabled(false)?;
        forms.SetIsGeneralAutofillEnabled(false)?;
    }
    Ok(())
}

/// Every way out of the page goes through the policy.
fn guard(
    window: &Rc<Window>,
    environment: &ICoreWebView2Environment,
    webview: &ICoreWebView2,
) -> Result<()> {
    let mut token = 0;
    let policy: &Rc<RefCell<RendererPolicy>> = &window.policy;

    let target = Rc::downgrade(window);
    let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let (Some(args), Some(window)) = (args, target.upgrade()) else {
            return Ok(());
        };
        // SAFETY: arguments of the event that is being raised.
        let url = text(|out| unsafe { args.Uri(out) })?;
        let allowed = window
            .policy
            .borrow_mut()
            .check(RequestKind::Navigation, &url)
            .is_ok();
        if allowed && window.expected.take() {
            return Ok(());
        }
        // SAFETY: as above.
        unsafe { args.SetCancel(true)? };
        if allowed {
            // The page goes to another of its own documents, or loads itself
            // again. That document needs a script of its own.
            let url = new_document(&window.url.borrow(), &url).to_owned();
            window.url.replace(url);
            window.want_document();
        }
        Ok(())
    }));
    // SAFETY: the handler keeps only a weak reference.
    unsafe { webview.add_NavigationStarting(&handler, &mut token)? };

    let frames = policy.clone();
    let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: arguments of the event that is being raised.
        let url = text(|out| unsafe { args.Uri(out) })?;
        if frames.borrow_mut().check(RequestKind::Frame, &url).is_err() {
            // SAFETY: as above.
            unsafe { args.SetCancel(true)? };
        }
        Ok(())
    }));
    // SAFETY: the handler owns what it uses.
    unsafe { webview.add_FrameNavigationStarting(&handler, &mut token)? };

    let windows = policy.clone();
    let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: arguments of the event that is being raised. Handled without a
        // window, nothing opens, here or in a browser.
        let url = unsafe {
            args.SetHandled(true)?;
            text(|out| args.Uri(out))?
        };
        let _ = windows.borrow_mut().check(RequestKind::NewWindow, &url);
        Ok(())
    }));
    // SAFETY: as above.
    unsafe { webview.add_NewWindowRequested(&handler, &mut token)? };

    // A download is no navigation, no window and no request that the CSP sees.
    let files = policy.clone();
    let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: arguments of the event that is being raised. Cancelled and
        // handled, there is no file and nothing on the screen.
        let url = unsafe {
            args.SetCancel(true)?;
            args.SetHandled(true)?;
            let download = args.DownloadOperation()?;
            text(|out| download.Uri(out))?
        };
        let _ = files.borrow_mut().check(RequestKind::Download, &url);
        Ok(())
    }));
    // SAFETY: as above.
    unsafe {
        webview
            .cast::<ICoreWebView2_4>()?
            .add_DownloadStarting(&handler, &mut token)?;
    }

    let handler = PermissionRequestedEventHandler::create(Box::new(|_, args| match args {
        // SAFETY: arguments of the event that is being raised.
        Some(args) => unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) },
        None => Ok(()),
    }));
    // SAFETY: as above.
    unsafe { webview.add_PermissionRequested(&handler, &mut token)? };

    let (assets, environment) = (policy.clone(), environment.clone());
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: arguments of the event that is being raised, and a stream over
        // a copy of the bytes.
        unsafe {
            let request = args.Request()?;
            let url = text(|out| request.Uri(out))?;
            let method = text(|out| request.Method(out))?;
            let answer = assets.borrow_mut().respond(&method, &url);
            let headers: Vec<String> = answer
                .headers()
                .iter()
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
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
    // SAFETY: as above.
    unsafe {
        webview.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        webview.add_WebResourceRequested(&handler, &mut token)
    }
}

/// What the core has to know.
fn listen(
    ui: &Rc<Ui>,
    window: &Rc<Window>,
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
) -> Result<()> {
    let mut token = 0;
    let target = Rc::downgrade(window);
    let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        let (Some(args), Some(window)) = (args, target.upgrade()) else {
            return Ok(());
        };
        // SAFETY: arguments of the event that is being raised.
        let source = text(|out| unsafe { args.Source(out) })?;
        let mut policy = window.policy.borrow_mut();
        // The event is for the top document only. One of another origin cannot
        // load; this does not depend on that.
        if !source.starts_with(policy.origin().base_url()) {
            return Ok(());
        }
        // Not every message is a text.
        // SAFETY: as above.
        let Ok(text) = text(|out| unsafe { args.TryGetWebMessageAsString(out) }) else {
            return Ok(());
        };
        // The core may be busy. What the bridge would refuse anyway must not pile
        // up until then.
        if text.len() <= MAX_REQUEST && !policy.observe_message(&text) {
            window.pass_on(text);
        }
        Ok(())
    }));
    // SAFETY: the handler keeps only a weak reference.
    unsafe { webview.add_WebMessageReceived(&handler, &mut token)? };

    let (owner, target) = (Rc::downgrade(ui), Rc::downgrade(window));
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let (Some(args), Some(ui)) = (args, owner.upgrade()) else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        // SAFETY: arguments of the event that is being raised.
        unsafe { args.ProcessFailedKind(&mut kind)? };
        let reason = match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                // Every view is gone; the next document starts it again.
                ui.engine.replace(EngineState::Stopped);
                "the engine ended"
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => "its process ended",
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => "it does not answer",
            // The engine starts its helpers again by itself.
            _ => return Ok(()),
        };
        // The view must not be closed while it raises an event.
        let target = target.clone();
        ui.later(move |ui| {
            if let Some(window) = target.upgrade() {
                window.lost(ui, reason);
            }
        });
        Ok(())
    }));
    // SAFETY: as above.
    unsafe { webview.add_ProcessFailed(&handler, &mut token)? };

    let target = Rc::downgrade(window);
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let (Some(args), Some(window)) = (args, target.upgrade()) else {
            return Ok(());
        };
        let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
        // SAFETY: arguments of the event that is being raised. The engine asks
        // before the page gets the key, so no page can keep Escape to itself.
        unsafe {
            args.KeyEventKind(&mut kind)?;
            args.VirtualKey(&mut key)?;
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && key == u32::from(VK_ESCAPE.0)
                && window.escape()
            {
                args.SetHandled(true)?;
            }
        }
        Ok(())
    }));
    // SAFETY: as above.
    unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) }
}

/// Loads the document that the core gave a script for.
pub(super) fn load(ui: &Rc<Ui>, window: &Rc<Window>) {
    let (webview, old) = match &mut *window.view.borrow_mut() {
        View::Running {
            webview, script, ..
        } => (webview.clone(), script.take()),
        View::Starting => return,
        View::None => {
            ui.later({
                let target = Rc::downgrade(window);
                move |ui| {
                    if let Some(window) = target.upgrade()
                        && matches!(*window.view.borrow(), View::None)
                    {
                        start(ui, &window);
                    }
                }
            });
            return;
        }
    };
    let Some(script) = window.script.take() else {
        return;
    };
    let (owner, target) = (Rc::downgrade(ui), Rc::downgrade(window));
    let handler =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            let (Some(ui), Some(window)) = (owner.upgrade(), target.upgrade()) else {
                return Ok(());
            };
            let navigated = result.and_then(|()| {
                let webview = match &mut *window.view.borrow_mut() {
                    View::Running {
                        webview, script, ..
                    } => {
                        *script = Some(id);
                        webview.clone()
                    }
                    _ => return Ok(()),
                };
                window.expected.set(true);
                let url = HSTRING::from(window.url.borrow().as_str());
                // SAFETY: a view of this thread and a text that outlives the call.
                unsafe { webview.Navigate(&url) }
            });
            if let Err(error) = navigated {
                window.lost(&ui, &format!("its document did not load: {error}"));
            }
            Ok(())
        }));
    // SAFETY: a view of this thread and texts that outlive the calls.
    let added = unsafe {
        if let Some(old) = old {
            let _ = webview.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
        }
        webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler)
    };
    if let Err(error) = added {
        window.lost(ui, &format!("its document did not load: {error}"));
    }
}

impl View {
    /// Covers the part of the window that is the page's.
    pub(super) fn fit(&self, page: crate::displays::Rect, shown: bool) {
        if let Self::Running { controller, .. } = self {
            // SAFETY: a controller of this thread.
            unsafe {
                let _ = controller.SetBounds(to_win(page));
                let _ = controller.SetIsVisible(shown);
                let _ = controller.NotifyParentWindowPositionChanged();
            }
        }
    }

    pub(super) fn focus(&self) {
        if let Self::Running { controller, .. } = self {
            // SAFETY: a controller of this thread.
            let _ = unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
        }
    }

    pub(super) fn post(&self, text: &str) {
        if let Self::Running { webview, .. } = self {
            // SAFETY: a view of this thread and a text that outlives the call.
            let _ = unsafe { webview.PostWebMessageAsString(&HSTRING::from(text)) };
        }
    }

    pub(super) fn close(self) {
        if let Self::Running { controller, .. } = self {
            // SAFETY: a controller of this thread, not used again.
            let _ = unsafe { controller.Close() };
        }
    }
}
