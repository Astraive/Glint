//! The permission-checked bridge between a theme page and the core (RND-003,
//! SDK-005). The page's side is `@glint/sdk`.
//!
//! A native adapter opens a page here for each webview, injects the returned
//! script, hands over every text the page posts and shows the page every text
//! that comes back. It decides nothing. Who a page is follows from the webview a
//! text came from; a page can only prove with its token that it is still the
//! document the adapter opened, never claim another theme or surface.

mod methods;
mod page;
mod settings;

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use glint_events::{
    Brightness, BusError, Delivery, EventBus, Provider, ProviderError, Volume, Workspaces,
};
use glint_platform::{Availability, CapabilityId, CapabilitySnapshot, ErrorCategory};
pub use glint_surfaces::{Bounds, RenderContext};
use serde_json::{Value, json};

use methods::{Method, Setting};
pub use page::PageScope;
use page::{Page, Port};
pub use settings::{MAX_SETTINGS, SettingsStore};

use crate::policy::{RefusalLog, RefusalReason, RequestKind, WEBVIEW_PORT};

/// Protocol version of every message.
pub const BRIDGE_VERSION: u32 = 1;
/// How long a page token is valid. [`Bridge::poll`] replaces it in time.
pub const TOKEN_LIFETIME: Duration = Duration::from_secs(300);
/// Requests a page may send in a burst, and then per second.
pub const REQUEST_BURST: u32 = 240;
/// See [`REQUEST_BURST`].
pub const REQUESTS_PER_SECOND: u32 = 120;
/// The longest request in bytes.
pub const MAX_REQUEST: usize = 64 * 1024;
/// The most subscriptions one page holds.
pub const MAX_SUBSCRIPTIONS: usize = 32;
/// The most channels the surfaces of one release use.
pub const MAX_CHANNELS: usize = 32;

/// Starts every text a page posts, before the token and the request.
const REQUEST_PREFIX: &str = "glint.bridge ";
/// Starts the text that gives a page its next token.
const TOKEN_PREFIX: &str = "glint.token ";

/// Starts the text that gives a page the style sheet of the user's accessibility
/// settings.
const STYLE_PREFIX: &str = "glint.style ";
/// What a page says once it can hear the bridge. What it was told before is lost.
const LISTENING: &str = "glint.listening";

/// Puts `window.glintHost` on the page and, before the first thing is drawn, the
/// style sheet of the user's accessibility settings (A11Y-004). `TOKEN` and `STYLE`
/// are replaced per document and `PORT` by [`WEBVIEW_PORT`].
const PAGE_SCRIPT: &str = "(() => {
  const host = PORT;
  if (!host) return;
  const post = host.postMessage.bind(host);
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(STYLE);
  document.adoptedStyleSheets.push(sheet);
  let token = 'TOKEN';
  const port = {
    onmessage: null,
    post: (text) => post('glint.bridge ' + token + ' ' + text),
  };
  const receive = (text) => {
    if (typeof text !== 'string') return;
    if (text.startsWith('glint.token ')) token = text.slice(12);
    else if (text.startsWith('glint.style ')) sheet.replaceSync(text.slice(12));
    else port.onmessage?.(text);
  };
  window.chrome?.webview?.addEventListener('message', (event) => receive(event.data));
  Object.defineProperty(window, 'glintHost', { value: port });
  Object.defineProperty(window, 'glintReceive', { value: receive });
  post('glint.listening');
})();";

/// The class of a refused or failed request, as the SDK knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BridgeErrorKind {
    /// The request is not valid, or this host or system cannot do it.
    Unsupported,
    /// The theme does not declare it, or the user did not allow it.
    PermissionDenied,
    /// It cannot be done now.
    Unavailable,
    /// The system did not answer in time.
    Timeout,
    /// Anything else.
    Failure,
}

impl BridgeErrorKind {
    /// The wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::PermissionDenied => "permission-denied",
            Self::Unavailable => "unavailable",
            Self::Timeout => "timeout",
            Self::Failure => "failure",
        }
    }
}

/// Why a request was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeError {
    /// The class.
    pub kind: BridgeErrorKind,
    /// For a theme author. Never holds data of the user or of another theme.
    pub message: String,
}

impl BridgeError {
    /// An error.
    pub fn new(kind: BridgeErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn denied(message: impl Into<String>) -> Self {
        Self::new(BridgeErrorKind::PermissionDenied, message)
    }

    fn unsupported(message: impl Into<String>) -> Self {
        Self::new(BridgeErrorKind::Unsupported, message)
    }

    fn json(&self) -> Value {
        json!({ "kind": self.kind.as_str(), "message": self.message })
    }
}

/// What the bridge has the core do, after it checked that the page may. There
/// is nothing here that takes a path, a command or an address.
pub trait BridgeHost {
    /// Show a surface of the page's theme, or hide it when it is shown.
    ///
    /// # Errors
    ///
    /// Why it could not.
    fn toggle_surface(&mut self, id: &str) -> Result<(), BridgeError>;
    /// Show a surface of the page's theme; one that is shown stays.
    ///
    /// # Errors
    ///
    /// Why it could not.
    fn show_surface(&mut self, id: &str) -> Result<(), BridgeError>;
    /// Hide a surface of the page's theme.
    ///
    /// # Errors
    ///
    /// Why it could not.
    fn close_surface(&mut self, id: &str) -> Result<(), BridgeError>;
    /// Change the volume or mute state, and return what the system reports then.
    ///
    /// # Errors
    ///
    /// Why it could not. The caller shows the old value again.
    fn set_audio(
        &mut self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, BridgeError>;
    /// Switch to a workspace, counted from 1, and return what the system reports
    /// then.
    ///
    /// # Errors
    ///
    /// Why it could not.
    fn switch_workspace(&mut self, index: u32) -> Result<Workspaces, BridgeError>;
    /// Change the brightness of the display, and return what the system reports
    /// then.
    ///
    /// # Errors
    ///
    /// Why it could not. A host without a way to do it says `unsupported`.
    fn set_brightness(&mut self, percent: u8) -> Result<Brightness, BridgeError> {
        let _ = percent;
        Err(BridgeError::unsupported("this host cannot do that"))
    }
    /// Put the computer to sleep. The page has asked the user; the user allowed
    /// the theme to do this at all.
    ///
    /// # Errors
    ///
    /// Why it could not. A host without a way to do it says `unsupported`.
    fn sleep(&mut self) -> Result<(), BridgeError> {
        Err(BridgeError::unsupported("this host cannot do that"))
    }
    /// Shut the computer down, or restart it. As for [`sleep`](Self::sleep).
    ///
    /// # Errors
    ///
    /// As for [`sleep`](Self::sleep).
    fn shut_down(&mut self, restart: bool) -> Result<(), BridgeError> {
        let _ = restart;
        Err(BridgeError::unsupported("this host cannot do that"))
    }
}

/// A page of a webview the adapter owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageId(u64);

/// A text for a page.
pub type Outgoing = (PageId, String);

/// All open theme pages of one core. It belongs to one thread, like the
/// [`EventBus`] it reads.
pub struct Bridge<P: Provider> {
    events: EventBus<P>,
    capabilities: CapabilitySnapshot,
    settings: SettingsStore,
    pages: BTreeMap<PageId, Page<P::Lease>>,
    /// The last value of each channel, per release digest.
    channels: BTreeMap<String, BTreeMap<String, Setting>>,
    outbox: Vec<Outgoing>,
    refused: RefusalLog,
    next: u64,
}

impl<P: Provider> Bridge<P> {
    /// A bridge without pages. Nothing is available until
    /// [`set_capabilities`](Self::set_capabilities).
    pub fn new(events: EventBus<P>, settings: SettingsStore) -> Self {
        Self {
            events,
            capabilities: CapabilitySnapshot::empty("none"),
            settings,
            pages: BTreeMap::new(),
            channels: BTreeMap::new(),
            outbox: Vec::new(),
            refused: RefusalLog::default(),
            next: 0,
        }
    }

    /// What pages asked for and did not get, counted. It has the name of the
    /// request and never its parameters.
    pub fn refusals(&self) -> &RefusalLog {
        &self.refused
    }

    /// The event bus, for publishing readings.
    pub fn events(&mut self) -> &mut EventBus<P> {
        &mut self.events
    }

    /// A document is about to load in a webview. Returns the page and the script
    /// to run before any script of the theme. For a reload or a navigation,
    /// [`close`](Self::close) the page and open it again: the old document's
    /// token and subscriptions end there.
    ///
    /// # Errors
    ///
    /// [`BridgeErrorKind::Failure`] when the system gives no random numbers.
    pub fn open(
        &mut self,
        scope: PageScope,
        now: Instant,
    ) -> Result<(PageId, String), BridgeError> {
        let settings = self.capabilities.accessibility();
        let page = Page::new(scope, settings, now)?;
        let script = PAGE_SCRIPT
            .replace("PORT", WEBVIEW_PORT)
            .replace("STYLE", &json!(page.scope.style(settings)).to_string())
            .replace("TOKEN", page.token());
        self.next += 1;
        let id = PageId(self.next);
        self.pages.insert(id, page);
        Ok((id, script))
    }

    /// The document is gone.
    pub fn close(&mut self, page: PageId) {
        let Some(closed) = self.pages.remove(&page) else {
            return;
        };
        self.outbox.retain(|(id, _)| *id != page);
        let digest = closed.digest().to_owned();
        // The last values go with the last surface of the release.
        if !self.pages.values().any(|page| page.digest() == digest) {
            self.channels.remove(&digest);
        }
    }

    /// What the system offers now, and what the user needs to see it.
    /// [`poll`](Self::poll) tells the pages; one that is open keeps the tokens it
    /// read, but is drawn with the new ones.
    pub fn set_capabilities(&mut self, capabilities: CapabilitySnapshot) {
        self.capabilities = capabilities;
    }

    /// The user changed what this release may use. Its pages get new tokens, and
    /// [`poll`](Self::poll) tells them.
    ///
    /// # Errors
    ///
    /// [`BridgeErrorKind::Failure`] when the system gives no random numbers. The
    /// grants count all the same, and the old tokens are gone.
    pub fn set_grants(
        &mut self,
        digest: &str,
        granted: &BTreeSet<CapabilityId>,
        now: Instant,
    ) -> Result<(), BridgeError> {
        let mut result = Ok(());
        for (id, page) in &mut self.pages {
            if page.digest() != digest {
                continue;
            }
            page.scope.granted.clone_from(granted);
            match page.renew(now, false) {
                Ok(()) => self.outbox.push((*id, token_message(page.token()))),
                Err(error) => result = Err(error),
            }
        }
        result
    }

    /// The style sheet for a page that has just begun to listen, when the user's
    /// settings changed after its script was made. Only the first time counts.
    fn missed(&mut self, id: PageId) -> Option<String> {
        let page = self.pages.get_mut(&id)?;
        let drawn = page.drawn.take()?;
        (drawn != page.settings)
            .then(|| format!("{STYLE_PREFIX}{}", page.scope.style(page.settings)))
    }

    /// Whether this page, showing this document, may call `method` now. Every
    /// request goes through here, so nothing that was allowed once stays allowed.
    fn authorize(
        &self,
        id: PageId,
        token: &str,
        method: &Method,
        now: Instant,
    ) -> Result<(), BridgeError> {
        let page = self
            .pages
            .get(&id)
            .ok_or_else(|| BridgeError::denied("this page is closed"))?;
        page.check_token(token, now)?;
        for (capability, write) in method.capabilities() {
            check(&page.scope, &self.capabilities, capability, write)?;
        }
        if let Method::ToggleSurface(id) | Method::ShowSurface(id) | Method::CloseSurface(id) =
            method
            && !page.scope.surfaces.contains(id)
        {
            return Err(BridgeError::denied(
                "the theme does not declare this surface",
            ));
        }
        Ok(())
    }

    /// A text the page's webview posted. The answer goes to the same page, and
    /// [`poll`](Self::poll) has what other pages get to know. Text that is not a
    /// request gets no answer.
    pub fn receive(
        &mut self,
        page: PageId,
        text: &str,
        host: &mut dyn BridgeHost,
        now: Instant,
    ) -> Option<String> {
        if text == LISTENING {
            return self.missed(page);
        }
        let (token, request) = text.strip_prefix(REQUEST_PREFIX)?.split_once(' ')?;
        // Before anything is parsed: a flood costs a page its own answers only.
        let allowed = self
            .pages
            .get_mut(&page)
            .is_some_and(|page| page.take_request(now));
        let Some(envelope) = (request.len() <= MAX_REQUEST)
            .then(|| methods::Envelope::parse(request))
            .flatten()
        else {
            self.refuse(RefusalReason::UnknownRequest, "");
            return None;
        };
        let result = if allowed {
            Method::parse(&envelope).and_then(|method| {
                self.authorize(page, token, &method, now)?;
                self.perform(page, &envelope.request_id, method, host)
            })
        } else {
            Err(BridgeError::new(
                BridgeErrorKind::Unavailable,
                "too many requests; slow down",
            ))
        };
        if let Err(error) = &result {
            let reason = match error.kind {
                BridgeErrorKind::PermissionDenied => Some(RefusalReason::PermissionDenied),
                BridgeErrorKind::Unsupported => Some(RefusalReason::UnknownRequest),
                _ if !allowed => Some(RefusalReason::TooMany),
                // The theme may ask; it just did not work.
                _ => None,
            };
            if let Some(reason) = reason {
                self.refuse(reason, envelope.method());
            }
        }
        let answer = match result {
            Ok(Some(value)) => json!({
                "version": BRIDGE_VERSION,
                "requestId": envelope.request_id,
                "ok": true,
                "value": value,
            }),
            Ok(None) => return None,
            Err(error) => json!({
                "version": BRIDGE_VERSION,
                "requestId": envelope.request_id,
                "ok": false,
                "error": error.json(),
            }),
        };
        Some(answer.to_string())
    }

    /// A host dropped this many texts of pages before they got here, because they
    /// came faster than it carries them.
    pub fn overflowed(&mut self, texts: u64) {
        let (kind, reason) = (RequestKind::Bridge, RefusalReason::TooMany);
        self.refused
            .record_times(kind, reason, String::new(), texts);
    }

    fn refuse(&mut self, reason: RefusalReason, method: &str) {
        // A page chooses this text, so only what a method name can hold is kept.
        let name: String = method
            .chars()
            .filter(|c| c.is_ascii_alphabetic() || *c == '.')
            .take(40)
            .collect();
        self.refused.record(RequestKind::Bridge, reason, name);
    }

    /// `None` when the request has no answer.
    fn perform(
        &mut self,
        id: PageId,
        request: &str,
        method: Method,
        host: &mut dyn BridgeHost,
    ) -> Result<Option<Value>, BridgeError> {
        let Some(page) = self.pages.get_mut(&id) else {
            return Ok(None);
        };
        let value = match method {
            Method::GetCapability(id) => availability(&page.scope, &self.capabilities, &id).json(),
            Method::ToggleSurface(id) => {
                host.toggle_surface(&id)?;
                Value::Null
            }
            Method::ShowSurface(id) => {
                host.show_surface(&id)?;
                Value::Null
            }
            Method::Sleep => {
                host.sleep()?;
                Value::Null
            }
            Method::ShutDown { restart } => {
                host.shut_down(restart)?;
                Value::Null
            }
            Method::CloseSurface(id) => {
                host.close_surface(&id)?;
                Value::Null
            }
            Method::SetAudio(change) => methods::reading(glint_events::SystemEvent::Volume(
                host.set_audio(change.percent, change.muted)?,
            )),
            Method::SetBrightness(percent) => methods::reading(
                glint_events::SystemEvent::Brightness(host.set_brightness(percent)?),
            ),
            Method::SwitchWorkspace(index) => methods::reading(
                glint_events::SystemEvent::Workspaces(host.switch_workspace(index)?),
            ),
            Method::GetSetting(key) => self
                .settings
                .get(&page.scope.release, &key)?
                .map_or(Value::Null, |setting| setting.json()),
            Method::SetSetting(key, value) => {
                self.settings.set(&page.scope.release, &key, &value)?;
                Value::Null
            }
            Method::GetContext => page
                .scope
                .context_json(self.capabilities.accessibility(), |id| {
                    availability(&page.scope, &self.capabilities, id).is_usable()
                }),
            Method::GetTokens => page.scope.tokens_json(self.capabilities.accessibility()),
            Method::Publish(channel, value) => {
                self.publish(id, channel, value)?;
                Value::Null
            }
            Method::Snapshot(topics) => {
                let (snapshot, _) = self.events.subscribe(topics).map_err(bus_error)?;
                methods::snapshot(&snapshot)
            }
            Method::SubscribeEvents(topics) => {
                page.check_port(request)?;
                let (snapshot, subscription) = self
                    .events
                    .subscribe(topics.iter().copied())
                    .map_err(bus_error)?;
                let port = Port::Events(topics, subscription);
                page.ports.insert(request.to_owned(), port);
                methods::snapshot(&snapshot)
            }
            Method::SubscribeCapabilities(ids) => {
                page.check_port(request)?;
                let last = observe(&page.scope, &self.capabilities, &ids);
                let value = methods::capabilities(&ids, &last);
                let port = Port::Capabilities(ids, last);
                page.ports.insert(request.to_owned(), port);
                value
            }
            Method::SubscribeChannel(channel) => {
                page.check_port(request)?;
                let last = self
                    .channels
                    .get(page.digest())
                    .and_then(|channels| channels.get(&channel))
                    .map_or(Value::Null, Setting::json);
                page.ports
                    .insert(request.to_owned(), Port::Channel(channel));
                last
            }
            Method::CloseSubscription => {
                page.ports.remove(request);
                return Ok(None);
            }
        };
        Ok(Some(value))
    }

    fn publish(
        &mut self,
        from: PageId,
        channel: String,
        value: Setting,
    ) -> Result<(), BridgeError> {
        let Some(digest) = self.pages.get(&from).map(|page| page.digest().to_owned()) else {
            return Ok(());
        };
        let channels = self.channels.entry(digest.clone()).or_default();
        if channels.len() >= MAX_CHANNELS && !channels.contains_key(&channel) {
            return Err(BridgeError::new(
                BridgeErrorKind::Failure,
                format!("a theme uses at most {MAX_CHANNELS} channels"),
            ));
        }
        for (id, page) in &self.pages {
            if page.digest() != digest {
                continue;
            }
            for (request, port) in &page.ports {
                if matches!(port, Port::Channel(name) if *name == channel) {
                    let message = json!({ "type": "value", "value": value.json() });
                    self.outbox.push((*id, stream(request, message)));
                }
            }
        }
        channels.insert(channel, value);
        Ok(())
    }

    /// Everything the pages have to know since the last call. The adapter calls
    /// it after each change and at least every second, because it also renews
    /// tokens.
    pub fn poll(&mut self, now: Instant) -> Vec<Outgoing> {
        let mut out = std::mem::take(&mut self.outbox);
        let settings = self.capabilities.accessibility();
        for (id, page) in &mut self.pages {
            if page.settings != settings {
                page.settings = settings;
                out.push((*id, format!("{STYLE_PREFIX}{}", page.scope.style(settings))));
            }
            // Without random numbers the old token runs out, and the page with it.
            if page.token_is_old(now) && page.renew(now, true).is_ok() {
                out.push((*id, token_message(page.token())));
            }
            let mut closed = Vec::new();
            for (request, port) in &mut page.ports {
                match port {
                    Port::Channel(_) => {}
                    Port::Capabilities(ids, last) => {
                        let current = observe(&page.scope, &self.capabilities, ids);
                        if current != *last {
                            *last = current;
                            let readings = methods::capabilities(ids, last);
                            let message =
                                json!({ "type": "capabilities", "capabilities": readings });
                            out.push((*id, stream(request, message)));
                        }
                    }
                    Port::Events(topics, subscription) => {
                        let refused = topics
                            .iter()
                            .filter_map(|topic| methods::topic_capability(*topic))
                            .find_map(|capability| {
                                check(&page.scope, &self.capabilities, capability, false).err()
                            });
                        if let Some(error) = refused {
                            let message = json!({ "type": "closed", "error": error.json() });
                            out.push((*id, stream(request, message)));
                            closed.push(request.clone());
                            continue;
                        }
                        while let Some(delivery) = subscription.try_next() {
                            let message = match delivery {
                                Delivery::Update(update) => json!({
                                    "type": "update",
                                    "sequence": update.sequence,
                                    "event": methods::reading(update.event),
                                }),
                                Delivery::Resync(snapshot) => json!({
                                    "type": "snapshot",
                                    "snapshot": methods::snapshot(&snapshot),
                                }),
                            };
                            out.push((*id, stream(request, message)));
                        }
                    }
                }
            }
            for request in closed {
                page.ports.remove(&request);
            }
        }
        out
    }
}

/// A message of an open subscription.
fn stream(request: &str, mut message: Value) -> String {
    message["version"] = json!(BRIDGE_VERSION);
    message["requestId"] = json!(request);
    message.to_string()
}

fn token_message(token: &str) -> String {
    format!("{TOKEN_PREFIX}{token}")
}

/// A capability as this theme sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    /// Its manifest does not name it.
    Undeclared,
    /// The user has not allowed it.
    NotGranted,
    /// What the system says.
    System(Availability),
}

impl Seen {
    fn is_usable(&self) -> bool {
        matches!(self, Self::System(availability) if availability.is_usable())
    }

    fn json(&self) -> Value {
        match self {
            Self::Undeclared => json!({
                "state": "unavailable",
                "reason": {
                    "kind": "not-advertised",
                    "detail": "the theme's manifest does not declare it",
                },
            }),
            Self::NotGranted => json!({ "state": "permission-required" }),
            Self::System(availability) => serde_json::to_value(availability).unwrap_or_else(
                |_| json!({ "state": "unavailable", "reason": { "kind": "not-advertised", "detail": "unknown" } }),
            ),
        }
    }
}

fn availability(scope: &PageScope, capabilities: &CapabilitySnapshot, id: &CapabilityId) -> Seen {
    if !scope.declared.contains(id) {
        Seen::Undeclared
    } else if !scope.granted.contains(id) {
        Seen::NotGranted
    } else {
        Seen::System(capabilities.availability(id))
    }
}

fn observe(
    scope: &PageScope,
    capabilities: &CapabilitySnapshot,
    ids: &[CapabilityId],
) -> Vec<Seen> {
    ids.iter()
        .map(|id| availability(scope, capabilities, id))
        .collect()
}

/// Whether the theme may use a capability now.
fn check(
    scope: &PageScope,
    capabilities: &CapabilitySnapshot,
    id: &'static str,
    write: bool,
) -> Result<(), BridgeError> {
    let id = CapabilityId::parse(id)
        .map_err(|_| BridgeError::unsupported("this host does not know the capability"))?;
    match availability(scope, capabilities, &id) {
        Seen::Undeclared => Err(BridgeError::denied(format!(
            "the theme's manifest does not declare {id}"
        ))),
        Seen::NotGranted => Err(BridgeError::denied(format!(
            "the user has not allowed this theme to use {id}"
        ))),
        Seen::System(Availability::ReadOnly) if write => {
            Err(BridgeError::unsupported(format!("{id} is read-only here")))
        }
        Seen::System(state) => {
            let checked = if write {
                state.check_writable(&id)
            } else {
                state.check(&id)
            };
            checked.map_err(|error| {
                let kind = match error.category() {
                    ErrorCategory::Unsupported => BridgeErrorKind::Unavailable,
                    ErrorCategory::Permission => BridgeErrorKind::PermissionDenied,
                    ErrorCategory::Unavailable => BridgeErrorKind::Unavailable,
                    ErrorCategory::Timeout => BridgeErrorKind::Timeout,
                    _ => BridgeErrorKind::Failure,
                };
                BridgeError::new(kind, format!("{id}: {}", error.message()))
            })
        }
    }
}

fn bus_error(error: BusError) -> BridgeError {
    let kind = match error {
        BusError::Provider(_, ProviderError::Unsupported) => BridgeErrorKind::Unsupported,
        BusError::Provider(_, ProviderError::PermissionDenied) => BridgeErrorKind::PermissionDenied,
        BusError::Provider(_, ProviderError::Unavailable) => BridgeErrorKind::Unavailable,
        BusError::Provider(_, ProviderError::Timeout) => BridgeErrorKind::Timeout,
        _ => BridgeErrorKind::Failure,
    };
    BridgeError::new(kind, "the reading could not be started")
}
