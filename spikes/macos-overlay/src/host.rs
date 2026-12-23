//! AppKit window, WKWebView and the `--smoke` sequence. Everything runs on the
//! main thread, which `MainThreadMarker` proves at compile time.

use std::{
    cell::{Cell, RefCell},
    fmt,
    path::Path,
    process::ExitCode,
    rc::Rc,
    time::{Duration, Instant},
};

use block2::{DynBlock, RcBlock};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEventMask,
    NSFloatingWindowLevel, NSNormalWindowLevel, NSScreen, NSStatusWindowLevel, NSWindow,
    NSWindowCollectionBehavior, NSWindowOcclusionState, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSData, NSDate, NSDefaultRunLoopMode, NSDictionary, NSError, NSHTTPURLResponse, NSPoint,
    NSProcessInfo, NSRect, NSSize, NSString, NSURL, NSURLRequest, ns_string,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler,
    WKUIDelegate, WKURLSchemeHandler, WKURLSchemeTask, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
    WKWindowFeatures,
};
use serde_json::Value;

use crate::bundle::{self, NAVIGATIONS, ORIGIN, Options, PANEL_HEIGHT, SCHEME};

struct Failure(String);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "failure: {}", self.0)
    }
}

/// What the callbacks observed.
#[derive(Default)]
struct Seen {
    finished_loads: Cell<u32>,
    failed_loads: RefCell<Vec<String>>,
    blocked: RefCell<Vec<String>>,
    probes: RefCell<Option<Value>>,
    terminations: Cell<u32>,
    quit: Cell<bool>,
}

fn url_of(request: &NSURLRequest) -> String {
    request
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and Host has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Rc<Seen>]
    struct Host;

    unsafe impl NSObjectProtocol for Host {}

    unsafe impl WKURLSchemeHandler for Host {
        /// Answers the bundled origin from memory; anything else is 404.
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _view: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let request = unsafe { task.request() };
            let Some(url) = request.URL() else { return };
            let (status, asset) = match bundle::asset_for_url(&url_of(&request)) {
                Some(asset) => (200, asset),
                None => (
                    404,
                    bundle::Asset { mime: "text/plain", body: "", csp: Some(bundle::CSP) },
                ),
            };
            let length = asset.body.len().to_string();
            let mut headers = vec![
                ("Content-Type", asset.mime),
                ("Content-Length", length.as_str()),
                ("X-Content-Type-Options", "nosniff"),
            ];
            if let Some(csp) = asset.csp {
                headers.push(("Content-Security-Policy", csp));
            }
            let names: Vec<_> = headers.iter().map(|(name, _)| NSString::from_str(name)).collect();
            let values: Vec<_> = headers.iter().map(|(_, value)| NSString::from_str(value)).collect();
            let names: Vec<&NSString> = names.iter().map(|name| &**name).collect();
            let headers = NSDictionary::from_retained_objects(&names, &values);
            let Some(response) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                NSHTTPURLResponse::alloc(),
                &url,
                status,
                Some(ns_string!("HTTP/1.1")),
                Some(&headers),
            ) else {
                return;
            };
            // The task is answered synchronously, so it cannot have been stopped.
            unsafe {
                task.didReceiveResponse(&response);
                task.didReceiveData(&NSData::with_bytes(asset.body.as_bytes()));
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _view: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }

    unsafe impl WKNavigationDelegate for Host {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _view: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let request = unsafe { action.request() };
            let url = url_of(&request);
            if bundle::may_navigate(&url) {
                decide.call((WKNavigationActionPolicy::Allow,));
            } else {
                self.ivars().blocked.borrow_mut().push(format!("NavigationAction {url}"));
                decide.call((WKNavigationActionPolicy::Cancel,));
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>) {
            let loads = &self.ivars().finished_loads;
            loads.set(loads.get() + 1);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.ivars()
                .failed_loads
                .borrow_mut()
                .push(format!("{} {}", error.domain(), error.code()));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn did_terminate(&self, _view: &WKWebView) {
            let count = &self.ivars().terminations;
            count.set(count.get() + 1);
        }
    }

    unsafe impl WKUIDelegate for Host {
        /// Never creates a window, whatever the page asks for.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create(
            &self,
            _view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let request = unsafe { action.request() };
            let url = url_of(&request);
            self.ivars().blocked.borrow_mut().push(format!("Create {url}"));
            None
        }
    }

    unsafe impl WKScriptMessageHandler for Host {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let body = unsafe { message.body() };
            let Some(text) = body.downcast_ref::<NSString>().map(|text| text.to_string()) else {
                return;
            };
            if text == "quit" {
                self.ivars().quit.set(true);
            } else if let Some(report) = text.strip_prefix("probes:") {
                *self.ivars().probes.borrow_mut() = serde_json::from_str(report).ok();
            }
        }
    }
);

impl Host {
    fn new(mtm: MainThreadMarker, seen: Rc<Seen>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(seen);
        // SAFETY: NSObject's init takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

struct App {
    mtm: MainThreadMarker,
    application: Retained<NSApplication>,
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    content: Retained<WKUserContentController>,
    seen: Rc<Seen>,
    // The web view keeps only weak references to its delegates.
    _host: Retained<Host>,
}

pub fn run(options: &Options) -> ExitCode {
    let started = Instant::now();
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("error: AppKit needs the main thread");
        return ExitCode::from(1);
    };
    let result = App::new(mtm).and_then(|app| {
        app.load("panel.html")?;
        observe("first_load_ms", started.elapsed().as_millis());
        app.evaluate(
            "window.glintSpikeDeliver('workspaces:' + JSON.stringify([\
             { name: 'Desktop 1', focused: true }, { name: 'Desktop 2', focused: false }]))",
        );
        if options.smoke {
            return app.smoke(options.value.as_deref());
        }
        eprintln!("running: use the panel's Quit button or end the process to exit");
        while !app.seen.quit.get() {
            app.pump(Duration::from_secs(1));
        }
        Ok(true)
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

impl App {
    fn new(mtm: MainThreadMarker) -> Result<Self, Failure> {
        let application = NSApplication::sharedApplication(mtm);
        // No Dock icon and no menu bar of its own.
        application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        application.finishLaunching();
        let screen = NSScreen::mainScreen(mtm).ok_or_else(|| Failure("no screen".to_owned()))?;

        let seen = Rc::new(Seen::default());
        let host = Host::new(mtm, seen.clone());
        let content = unsafe { WKUserContentController::new(mtm) };
        let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
        // SAFETY: plain setters on objects owned by this thread.
        unsafe {
            content.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*host),
                ns_string!("glint"),
            );
            for (source, time) in [
                (
                    bundle::BRIDGE_SCRIPT,
                    WKUserScriptInjectionTime::AtDocumentStart,
                ),
                (
                    bundle::WORKSPACES_SCRIPT,
                    WKUserScriptInjectionTime::AtDocumentEnd,
                ),
            ] {
                content.addUserScript(
                    &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                        WKUserScript::alloc(mtm),
                        &NSString::from_str(source),
                        time,
                        true,
                    ),
                );
            }
            configuration.setUserContentController(&content);
            configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            configuration.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*host)),
                &NSString::from_str(SCHEME),
            );
        }

        // Directly below the menu bar, which the visible frame leaves out.
        let area = screen.visibleFrame();
        let height = f64::from(PANEL_HEIGHT);
        let frame = NSRect::new(
            NSPoint::new(area.origin.x, area.origin.y + area.size.height - height),
            NSSize::new(area.size.width, height),
        );
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the window is owned here, so closing must not release it.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setLevel(NSStatusWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let view = unsafe {
            let view = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), frame.size),
                &configuration,
            );
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*host)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*host)));
            view
        };
        window.setContentView(Some(&view));
        // Shows the window without activating the application.
        window.orderFrontRegardless();
        Ok(Self {
            mtm,
            application,
            window,
            view,
            content,
            seen,
            _host: host,
        })
    }

    fn smoke(&self, wallpaper: Option<&str>) -> Result<bool, Failure> {
        let mut failures = Vec::new();
        let mut check = |name: &str, passed: bool| {
            println!("check.{name} = {}", if passed { "pass" } else { "FAIL" });
            if !passed {
                failures.push(name.to_owned());
            }
        };
        observe(
            "macos",
            NSProcessInfo::processInfo().operatingSystemVersionString(),
        );

        self.pump(Duration::from_secs(1));
        for screen in NSScreen::screens(self.mtm) {
            observe(
                "screen",
                format!(
                    "{} visible {} scale {} safe area top {}",
                    rect(screen.frame()),
                    rect(screen.visibleFrame()),
                    screen.backingScaleFactor(),
                    screen.safeAreaInsets().top
                ),
            );
        }
        let frame = self.window.frame();
        observe(
            "window",
            format!("{} number {}", rect(frame), self.window.windowNumber()),
        );
        check("height_44", frame.size.height == f64::from(PANEL_HEIGHT));
        check(
            "takes_no_focus",
            !self.window.isKeyWindow() && !self.application.isActive(),
        );
        for (name, level) in [
            // kCGDesktopWindowLevel is INT32_MIN + 20: behind the desktop icons.
            ("desktop", i32::MIN as isize + 20),
            ("normal", NSNormalWindowLevel),
            ("floating", NSFloatingWindowLevel),
            ("status", NSStatusWindowLevel),
        ] {
            self.window.setLevel(level);
            self.window.orderFrontRegardless();
            self.pump(Duration::from_millis(500));
            let unoccluded = self
                .window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible);
            observe(
                &format!("level.{name}"),
                format!(
                    "{} visible={} unoccluded={unoccluded}",
                    self.window.level(),
                    self.window.isVisible()
                ),
            );
            check(
                &format!("level.{name}"),
                self.window.level() == level && self.window.isVisible(),
            );
        }

        // 1. The panel page with the CSP header and no other layer.
        let report = self.probe()?;
        observe("probes.csp", &report);
        check("page_styled_and_scripted", bundle::panel_works(&report));
        check("csp_blocks_all", bundle::csp_failures(&report).is_empty());
        observe("secure_context", &report["secureContext"]);

        // 2. A page without a policy, to show what the engine does on its own.
        self.load("control.html")?;
        observe("probes.no_policy", self.probe()?);

        // 3. The same page with only the content rules.
        self.add_content_rules()?;
        self.load("control.html")?;
        let report = self.probe()?;
        observe("probes.content_rules", &report);
        check(
            "content_rules_block_network",
            bundle::content_rule_failures(&report).is_empty(),
        );

        // 4. Navigation attempts from the panel with everything on.
        self.load("panel.html")?;
        for (name, script) in NAVIGATIONS {
            self.seen.blocked.borrow_mut().clear();
            let failed = self.seen.failed_loads.borrow().len();
            self.evaluate(script);
            self.pump(Duration::from_millis(700));
            let stayed = unsafe { self.view.URL() }
                .and_then(|url| url.absoluteString())
                .is_some_and(|url| url.to_string() == format!("{ORIGIN}panel.html"));
            observe(
                &format!("navigation.{name}"),
                format!(
                    "stayed={stayed} host_refused={:?} engine_refused={:?}",
                    self.seen.blocked.borrow(),
                    &self.seen.failed_loads.borrow()[failed..]
                ),
            );
            check(&format!("navigation.{name}"), stayed);
        }

        if let Some(image) = wallpaper {
            check(
                "wallpaper_set_and_restored",
                self.wallpaper(Path::new(image))?,
            );
        }

        // 5. The content process dies: the host must survive, notice, recover.
        // smoke.sh kills it when it sees this line. The process ID comes from a
        // private getter, which is fine for a spike and never for the product.
        // SAFETY: the getter takes nothing and returns a pid_t.
        let process: i32 = unsafe { msg_send![&*self.view, _webProcessIdentifier] };
        println!("smoke.kill_content_process = {process}");
        let noticed = self.pump_until(Duration::from_secs(20), || self.seen.terminations.get() > 0);
        observe("terminations", self.seen.terminations.get());
        if noticed {
            let restarted = Instant::now();
            self.load("panel.html")?;
            observe(
                "reload_after_termination_ms",
                restarted.elapsed().as_millis(),
            );
        }
        check("renderer_loss_noticed_and_recovered", noticed);

        self.window.close();
        println!(
            "result = {}",
            if failures.is_empty() {
                "PASS".to_owned()
            } else {
                format!("FAIL {failures:?}")
            }
        );
        Ok(failures.is_empty())
    }

    /// Sets the wallpaper of the main screen, reads it back and restores the
    /// previous one before returning.
    fn wallpaper(&self, image: &Path) -> Result<bool, Failure> {
        let image = image
            .canonicalize()
            .map_err(|e| Failure(format!("{}: {e}", image.display())))?;
        let screen =
            NSScreen::mainScreen(self.mtm).ok_or_else(|| Failure("no screen".to_owned()))?;
        let workspace = NSWorkspace::sharedWorkspace();
        let previous = workspace.desktopImageURLForScreen(&screen).ok_or_else(|| {
            Failure("the current wallpaper is unknown, so it could not be restored".to_owned())
        })?;
        let set = |url: &NSURL| {
            // SAFETY: no options are passed, so none can have the wrong type.
            unsafe {
                workspace.setDesktopImageURL_forScreen_options_error(
                    url,
                    &screen,
                    &NSDictionary::new(),
                )
            }
            .map_err(|e| Failure(format!("setDesktopImageURL: {e}")))?;
            self.pump(Duration::from_secs(1));
            Ok(workspace
                .desktopImageURLForScreen(&screen)
                .and_then(|url| url.path()))
        };
        let wanted = NSURL::fileURLWithPath(&NSString::from_str(&image.to_string_lossy()));
        let shown = set(&wanted);
        let restored = set(&previous)?;
        let shown = shown?;
        observe(
            "wallpaper",
            format!(
                "set={} restored={}",
                shown == wanted.path(),
                restored == previous.path()
            ),
        );
        Ok(shown == wanted.path() && restored == previous.path())
    }

    fn add_content_rules(&self) -> Result<(), Failure> {
        let store = unsafe { WKContentRuleListStore::defaultStore(self.mtm) }
            .ok_or_else(|| Failure("no content rule list store".to_owned()))?;
        let outcome = Rc::new(RefCell::new(None));
        let (slot, content) = (outcome.clone(), self.content.clone());
        let done = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
            // SAFETY: WebKit passes a valid list or a valid error.
            let result = match unsafe { (list.as_ref(), error.as_ref()) } {
                (Some(list), _) => {
                    unsafe { content.addContentRuleList(list) };
                    Ok(())
                }
                (None, error) => Err(Failure(format!(
                    "content rules: {}",
                    error.map_or_else(|| "no error given".to_owned(), |e| e.to_string())
                ))),
            };
            *slot.borrow_mut() = Some(result);
        });
        unsafe {
            store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                Some(ns_string!("glint-spike")),
                Some(&NSString::from_str(bundle::CONTENT_RULES)),
                Some(&done),
            );
        }
        self.pump_until(Duration::from_secs(30), || outcome.borrow().is_some());
        outcome.borrow_mut().take().unwrap_or_else(|| {
            Err(Failure(
                "content rules did not compile within 30 s".to_owned(),
            ))
        })
    }

    fn load(&self, page: &str) -> Result<(), Failure> {
        let before = self.seen.finished_loads.get();
        let url = NSURL::URLWithString(&NSString::from_str(&format!("{ORIGIN}{page}")))
            .ok_or_else(|| Failure(format!("{page} is no URL")))?;
        unsafe { self.view.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        if self.pump_until(Duration::from_secs(60), || {
            self.seen.finished_loads.get() > before
        }) {
            self.pump(Duration::from_millis(200));
            return Ok(());
        }
        Err(Failure(format!(
            "{page} did not load: {:?}",
            self.seen.failed_loads.borrow()
        )))
    }

    fn probe(&self) -> Result<Value, Failure> {
        self.seen.probes.borrow_mut().take();
        self.evaluate(bundle::PROBE_SCRIPT);
        self.pump_until(Duration::from_secs(60), || {
            self.seen.probes.borrow().is_some()
        });
        observe(
            "refused_by_host_during_probes",
            format!("{:?}", self.seen.blocked.take()),
        );
        self.seen
            .probes
            .borrow_mut()
            .take()
            .ok_or_else(|| Failure("the page probes did not report within 60 s".to_owned()))
    }

    fn evaluate(&self, script: &str) {
        let done = RcBlock::new(|_: *mut AnyObject, _: *mut NSError| {});
        unsafe {
            self.view
                .evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&done));
        }
    }

    fn pump(&self, time: Duration) {
        self.pump_until(time, || false);
    }

    /// Runs the application's event loop until `done` or the time limit.
    fn pump_until(&self, limit: Duration, done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if done() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            let event = self
                .application
                .nextEventMatchingMask_untilDate_inMode_dequeue(
                    NSEventMask::Any,
                    Some(&NSDate::dateWithTimeIntervalSinceNow(0.02)),
                    // SAFETY: a constant string of the framework.
                    unsafe { NSDefaultRunLoopMode },
                    true,
                );
            if let Some(event) = event {
                self.application.sendEvent(&event);
            }
        }
    }
}

fn rect(r: NSRect) -> String {
    format!(
        "({},{}) {}x{}",
        r.origin.x, r.origin.y, r.size.width, r.size.height
    )
}

fn observe(name: &str, value: impl fmt::Display) {
    println!("smoke.{name} = {value}");
}
