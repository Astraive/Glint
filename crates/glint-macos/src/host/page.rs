//! One theme page in WKWebView. Every request it makes is answered by the
//! renderer policy (`docs/security/renderer-policy.md`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use block2::{DynBlock, RcBlock};
use glint_renderer::bridge::MAX_REQUEST;
use glint_renderer::{
    RendererPolicy, RequestKind, VIOLATION_REPORTER, WEBRTC_REMOVER, new_document,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLRequest, ns_string,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationType, WKScriptMessage, WKScriptMessageHandler, WKUIDelegate,
    WKURLSchemeHandler, WKURLSchemeTask, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
    WKWindowFeatures,
};

/// The second layer behind the CSP: the engine loads nothing but `glint://`.
const CONTENT_RULES: &str = r#"[
  { "trigger": { "url-filter": ".*" }, "action": { "type": "block" } },
  { "trigger": { "url-filter": "^glint://" }, "action": { "type": "ignore-previous-rules" } }
]"#;

/// What a page tells its owner.
pub(super) trait PageEvents {
    /// Theme code posted `text` from the top frame.
    fn message(&self, text: &str);
    /// The page wants to go to another document of its package, for which the
    /// host has to call [`Document::load`].
    fn navigated(&self);
    /// The engine's process for the page ended.
    fn gone(&self, reason: String);
}

/// What the delegate of one web view knows.
pub(super) struct State {
    policy: RefCell<RendererPolicy>,
    /// The address of the document.
    url: RefCell<String>,
    /// The next navigation is the host's own.
    expected: Cell<bool>,
    events: Rc<dyn PageEvents>,
}

fn url_of(request: &NSURLRequest) -> String {
    request
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and PageDelegate has no
    // Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct PageDelegate;

    unsafe impl NSObjectProtocol for PageDelegate {}

    unsafe impl WKURLSchemeHandler for PageDelegate {
        /// Whatever the policy says, all of its headers included.
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _view: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            // SAFETY: a plain getter.
            let request = unsafe { task.request() };
            let Some(url) = request.URL() else { return };
            let method = request
                .HTTPMethod()
                .map(|method| method.to_string())
                .unwrap_or_default();
            let answer = self
                .ivars()
                .policy
                .borrow_mut()
                .respond(&method, &url_of(&request));
            let headers = answer.headers();
            let names = headers.map(|(name, _)| NSString::from_str(name));
            let values = headers.map(|(_, value)| NSString::from_str(value));
            let names: Vec<&NSString> = names.iter().map(|name| &**name).collect();
            let headers = NSDictionary::from_retained_objects(&names, &values);
            let Some(response) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                NSHTTPURLResponse::alloc(),
                &url,
                isize::try_from(answer.status).unwrap_or(500),
                Some(ns_string!("HTTP/1.1")),
                Some(&headers),
            ) else {
                return;
            };
            // SAFETY: the task is answered before this returns, so nobody has
            // stopped it.
            unsafe {
                task.didReceiveResponse(&response);
                task.didReceiveData(&NSData::with_bytes(&answer.body));
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _view: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }

    unsafe impl WKNavigationDelegate for PageDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _view: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: plain getters. No target frame means a new window.
            let (request, frame) = unsafe { (action.request(), action.targetFrame()) };
            let kind = match frame {
                None => RequestKind::NewWindow,
                Some(frame) if unsafe { frame.isMainFrame() } => RequestKind::Navigation,
                Some(_) => RequestKind::Frame,
            };
            // SAFETY: a plain getter.
            let reload = unsafe { action.navigationType() } == WKNavigationType::Reload;
            decide.call((if self.allows(kind, url_of(&request), reload) {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn did_terminate(&self, _view: &WKWebView) {
            self.ivars().events.gone("its process ended".to_owned());
        }
    }

    unsafe impl WKUIDelegate for PageDelegate {
        /// Never creates a window, whatever the page asks for.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create(
            &self,
            _view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: a plain getter.
            let request = unsafe { action.request() };
            self.allows(RequestKind::NewWindow, url_of(&request), false);
            None
        }
    }

    unsafe impl WKScriptMessageHandler for PageDelegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: plain getters.
            let (body, top) = unsafe { (message.body(), message.frameInfo().isMainFrame()) };
            let Some(text) = body.downcast_ref::<NSString>().map(NSString::to_string) else {
                return;
            };
            // What the bridge would refuse anyway must not wait for a busy core.
            if !top || text.len() > MAX_REQUEST {
                return;
            }
            if !self.ivars().policy.borrow_mut().observe_message(&text) {
                self.ivars().events.message(&text);
            }
        }
    }
);

impl PageDelegate {
    fn new(main_thread: MainThreadMarker, state: State) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(state);
        // SAFETY: NSObject's init takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }

    fn allows(&self, kind: RequestKind, url: String, reload: bool) -> bool {
        let state = self.ivars();
        if state.policy.borrow_mut().check(kind, &url).is_err() {
            return false;
        }
        if state.expected.take() || (!reload && is_same_document(&state.url.borrow(), &url)) {
            return true;
        }
        // Every document gets its own token, so the core has to open it.
        let url = new_document(&state.url.borrow(), &url).to_owned();
        state.url.replace(url);
        state.events.navigated();
        false
    }
}

/// Whether going to `url` stays on the document and only changes the fragment.
fn is_same_document(document: &str, url: &str) -> bool {
    let bare = |url: &str| url.split('#').next().map(str::to_owned);
    url.contains('#') && bare(document) == bare(url)
}

/// A web view, the policy of the one package it shows and the document it is at.
pub(super) struct Document {
    pub(super) view: Retained<WKWebView>,
    content: Retained<WKUserContentController>,
    // The web view keeps only weak references to its delegates.
    delegate: Retained<PageDelegate>,
    main_thread: MainThreadMarker,
}

impl Document {
    /// An empty view for the documents of the package of `policy`, first the one
    /// at `entry`.
    pub(super) fn new(
        main_thread: MainThreadMarker,
        policy: RendererPolicy,
        entry: String,
        rules: &WKContentRuleList,
        events: Rc<dyn PageEvents>,
    ) -> Self {
        let delegate = PageDelegate::new(
            main_thread,
            State {
                policy: RefCell::new(policy),
                url: RefCell::new(entry),
                expected: Cell::new(false),
                events,
            },
        );
        // SAFETY: plain setters on objects that this thread owns.
        let (view, content) = unsafe {
            let content = WKUserContentController::new(main_thread);
            content.addContentRuleList(rules);
            content.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*delegate),
                ns_string!("glint"),
            );
            let configuration = WKWebViewConfiguration::new(main_thread);
            configuration.setUserContentController(&content);
            configuration
                .setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(main_thread));
            configuration.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*delegate)),
                &NSString::from_str(glint_renderer::SCHEME),
            );
            let view = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(main_thread),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0)),
                &configuration,
            );
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            // WebKit has no public way to leave out its white background. Other
            // applications use this one; without it only the corners are white.
            if view.respondsToSelector(sel!(_setDrawsBackground:)) {
                let _: () = msg_send![&*view, _setDrawsBackground: false];
            }
            (view, content)
        };
        Self {
            view,
            content,
            delegate,
            main_thread,
        }
    }

    /// Loads the document. `script` runs before any script of the theme.
    pub(super) fn load(&self, script: &str) {
        let state = self.delegate.ivars();
        let Some(url) = NSURL::URLWithString(&NSString::from_str(&state.url.borrow())) else {
            return;
        };
        state.expected.set(true);
        // SAFETY: plain calls on objects that this thread owns.
        unsafe {
            self.content.removeAllUserScripts();
            for source in [WEBRTC_REMOVER, VIOLATION_REPORTER, script] {
                self.content.addUserScript(
                    &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                        WKUserScript::alloc(self.main_thread),
                        &NSString::from_str(source),
                        WKUserScriptInjectionTime::AtDocumentStart,
                        true,
                    ),
                );
            }
            self.view.loadRequest(&NSURLRequest::requestWithURL(&url));
        }
    }

    /// Gives the page a text, as `window.glintReceive` of the bridge takes it.
    pub(super) fn deliver(&self, text: &str) {
        let script = format!("window.glintReceive?.({})", serde_json::Value::from(text));
        let done = RcBlock::new(|_: *mut AnyObject, _: *mut NSError| {});
        // SAFETY: the block takes what WebKit passes and ignores it.
        unsafe {
            self.view
                .evaluateJavaScript_completionHandler(&NSString::from_str(&script), Some(&done));
        }
    }

    /// Lets go of the page, whose controller holds on to the delegate.
    pub(super) fn close(&self) {
        // SAFETY: plain calls on objects that this thread owns.
        unsafe {
            self.view.stopLoading();
            self.content.removeAllScriptMessageHandlers();
        }
        self.view.removeFromSuperview();
    }
}

/// Compiles the content rules and gives them to `done`, later and on the main
/// thread.
pub(super) fn content_rules(
    main_thread: MainThreadMarker,
    done: impl Fn(Result<Retained<WKContentRuleList>, String>) + 'static,
) {
    // SAFETY: a plain getter.
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(main_thread) }) else {
        return done(Err("WebKit has no store for content rules".to_owned()));
    };
    let compiled = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
        // SAFETY: WebKit passes a valid list or a valid error, or neither.
        done(match unsafe { (Retained::retain(list), error.as_ref()) } {
            (Some(list), _) => Ok(list),
            (None, error) => Err(format!(
                "the content rules do not compile: {}",
                error.map_or_else(|| "no reason given".to_owned(), ToString::to_string)
            )),
        });
    });
    // SAFETY: the block has the signature that WebKit calls.
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(ns_string!("glint")),
            Some(&NSString::from_str(CONTENT_RULES)),
            Some(&compiled),
        );
    }
}
