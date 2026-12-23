//! One theme page in WebKitGTK. Every request it makes is answered by the
//! renderer policy (`docs/security/renderer-policy.md`).

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use glint_renderer::{RendererPolicy, RequestKind, VIOLATION_REPORTER};
use gtk4::{gdk, gio, glib, prelude::*};
use webkit6::{
    NavigationPolicyDecision, NetworkSession, PolicyDecisionType, ResponsePolicyDecision,
    URIRequest, URISchemeRequest, URISchemeResponse, UserContentFilter, UserContentFilterStore,
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime, WebContext,
    WebView, prelude::*, soup,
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

/// Compiles the content rules. Blocks for some milliseconds.
pub(super) fn content_rules() -> Result<UserContentFilter, String> {
    let directory = glib::mkdtemp(std::env::temp_dir().join("glint-rules-XXXXXX"))
        .ok_or("no temporary directory for the content rules")?;
    let rules = compile(&directory);
    let _ = std::fs::remove_dir_all(directory);
    rules
}

fn compile(directory: &Path) -> Result<UserContentFilter, String> {
    let store = UserContentFilterStore::new(&directory.to_string_lossy());
    let source = glib::Bytes::from_static(CONTENT_RULES.as_bytes());
    glib::MainContext::default()
        .block_on(store.save_future("glint", &source))
        .map_err(|error| format!("the content rules do not compile: {error}"))
}

/// A web view, the policy of the one package it shows and the document it is at.
pub(super) struct Document {
    pub(super) view: WebView,
    content: UserContentManager,
    url: Rc<RefCell<String>>,
    /// The next navigation is the host's own.
    expected: Rc<Cell<bool>>,
}

impl Document {
    /// An empty view for the documents of the package of `policy`, first the one
    /// at `entry`.
    pub(super) fn new(
        policy: RendererPolicy,
        entry: String,
        rules: &UserContentFilter,
        events: &Rc<impl PageEvents + 'static>,
    ) -> Self {
        let policy = Rc::new(RefCell::new(policy));
        let url = Rc::new(RefCell::new(entry));
        let expected = Rc::new(Cell::new(false));
        let content = content(&policy, rules, events);
        let view = view(&policy, &content);
        follow_navigations(&view, &policy, &url, &expected, events);
        Self {
            view,
            content,
            url,
            expected,
        }
    }

    /// Loads the document. `script` runs before any script of the theme.
    pub(super) fn load(&self, script: &str) {
        self.content.remove_all_scripts();
        for source in [VIOLATION_REPORTER, script] {
            self.content.add_script(&UserScript::new(
                source,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &[],
                &[],
            ));
        }
        if std::env::var_os("GLINT_TRY_JS").is_some() {
            self.content.add_script(&UserScript::new(
                r#"(() => {
  let frames = 0;
  const count = () => { frames++; requestAnimationFrame(count); };
  requestAnimationFrame(count);
  const say = (when) => {
    const e = document.elementFromPoint(20, 20);
    const all = [...document.querySelectorAll('body *')].slice(0, 12).map((x) => {
      const r = x.getBoundingClientRect(); const c = getComputedStyle(x);
      return x.tagName + '.' + x.className + ' ' + [r.x, r.y, r.width, r.height].map(Math.round) + ' o' + c.opacity + ' ' + c.color + ' ' + c.backgroundColor;
    });
    window.webkit.messageHandlers.glint.postMessage('diag ' + JSON.stringify({ when, path: location.pathname, w: innerWidth, h: innerHeight, dpr: devicePixelRatio, vis: document.visibilityState, frames, at: e?.tagName, text: document.body?.innerText?.slice(0, 60), root: document.documentElement.outerHTML.slice(0, 200), dark: matchMedia('(prefers-color-scheme: dark)').matches, all }));
  };
  setTimeout(() => say(300), 300); setTimeout(() => say(3000), 3000);
})();"#,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &[],
                &[],
            ));
        }
        self.expected.set(true);
        self.view.load_uri(&self.url.borrow());
    }

    /// Gives the page a text, as `window.glintReceive` of the bridge takes it.
    pub(super) fn deliver(&self, text: &str) {
        let script = format!("window.glintReceive?.({})", serde_json::Value::from(text));
        self.view
            .evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
    }
}

fn content(
    policy: &Rc<RefCell<RendererPolicy>>,
    rules: &UserContentFilter,
    events: &Rc<impl PageEvents + 'static>,
) -> UserContentManager {
    let content = UserContentManager::new();
    content.add_filter(rules);
    content.register_script_message_handler("glint", None);
    let (events, policy) = (events.clone(), policy.clone());
    content.connect_script_message_received(Some("glint"), move |_, value| {
        // A frame could post as well, but the policy never lets one load.
        let text = value.to_str();
        if text.starts_with("diag ") {
            eprintln!("{text}");
            return;
        }
        if !policy.borrow_mut().observe_message(&text) {
            events.message(&text);
        }
    });
    content
}

fn view(policy: &Rc<RefCell<RendererPolicy>>, content: &UserContentManager) -> WebView {
    let context = WebContext::new();
    if let Some(security) = context.security_manager() {
        security.register_uri_scheme_as_secure(glint_renderer::SCHEME);
        security.register_uri_scheme_as_cors_enabled(glint_renderer::SCHEME);
    }
    let on_request = policy.clone();
    context.register_uri_scheme(glint_renderer::SCHEME, move |request| {
        answer(&mut on_request.borrow_mut(), request);
    });

    let view = WebView::builder()
        .web_context(&context)
        .network_session(&NetworkSession::new_ephemeral())
        .user_content_manager(content)
        .build();
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_enable_developer_extras(false);
        settings.set_allow_modal_dialogs(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_enable_webrtc(false);
        settings.set_enable_media_stream(false);
    }
    // The theme decides what is behind its page.
    view.set_background_color(&gdk::RGBA::TRANSPARENT);
    view.connect_context_menu(|_, _, _| true);
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    let on_create = policy.clone();
    view.connect_create(move |_, action| {
        let url = url_of(action.request());
        let _ = on_create.borrow_mut().check(RequestKind::NewWindow, &url);
        None
    });
    view
}

fn url_of(request: Option<URIRequest>) -> String {
    request
        .and_then(|request| request.uri())
        .map(String::from)
        .unwrap_or_default()
}

fn follow_navigations(
    view: &WebView,
    policy: &Rc<RefCell<RendererPolicy>>,
    document: &Rc<RefCell<String>>,
    expected: &Rc<Cell<bool>>,
    events: &Rc<impl PageEvents + 'static>,
) {
    let on_end = events.clone();
    view.connect_web_process_terminated(move |_, reason| {
        on_end.gone(format!("its process ended ({reason:?})"));
    });
    let (policy, document) = (policy.clone(), document.clone());
    let (expected, events) = (expected.clone(), events.clone());
    view.connect_decide_policy(move |_, decision, kind| {
        let url = if kind == PolicyDecisionType::Response {
            let response = decision.downcast_ref::<ResponsePolicyDecision>();
            url_of(response.and_then(ResponsePolicyDecision::request))
        } else {
            let navigation = decision.downcast_ref::<NavigationPolicyDecision>();
            let action = navigation.and_then(NavigationPolicyDecision::navigation_action);
            url_of(action.and_then(|action| action.request()))
        };
        // The engine does not say whether a navigation is for a frame.
        let request = match kind {
            PolicyDecisionType::NewWindowAction => RequestKind::NewWindow,
            _ => RequestKind::Navigation,
        };
        let allowed = policy.borrow_mut().check(request, &url).is_ok();
        let elsewhere = kind == PolicyDecisionType::NavigationAction
            && !expected.take()
            && !is_same_document(&document.borrow(), &url);
        if allowed && !elsewhere {
            decision.use_();
            return true;
        }
        decision.ignore();
        if allowed {
            // Every document gets its own token, so the core has to open it.
            document.replace(url);
            events.navigated();
        }
        true
    });
}

/// Whether going to `url` stays on the document and only changes the fragment.
fn is_same_document(document: &str, url: &str) -> bool {
    let bare = |url: &str| url.split('#').next().map(str::to_owned);
    url.contains('#') && bare(document) == bare(url)
}

/// Whatever the policy says, all of its headers included.
fn answer(policy: &mut RendererPolicy, request: &URISchemeRequest) {
    let url = request.uri().map(String::from).unwrap_or_default();
    let method = request.http_method().map(String::from).unwrap_or_default();
    let answer = policy.respond(&method, &url);
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    for (name, value) in answer.headers() {
        headers.append(name, value);
    }
    let body = glib::Bytes::from_owned(answer.body);
    let length = i64::try_from(body.len()).unwrap_or(-1);
    let response = URISchemeResponse::new(&gio::MemoryInputStream::from_bytes(&body), length);
    response.set_status(answer.status.into(), None);
    response.set_content_type(answer.content_type);
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}
