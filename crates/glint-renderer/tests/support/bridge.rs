//! A bridge over a scripted system: providers and actions are in memory, and
//! the settings are in a real database in a temporary directory.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::time::{Duration, Instant};

use glint_events::{
    Activation, Brightness, EventBus, Provider, ProviderError, SystemEvent, Volume, Workspaces,
};
use glint_platform::mock::MockAdapter;
use glint_platform::{
    Availability, Capability, CapabilityId, CapabilityService, IntegrationEffect,
};
use glint_renderer::bridge::{
    Bounds, Bridge, BridgeError, BridgeErrorKind, BridgeHost, Outgoing, PageId, PageScope,
    RenderContext, SettingsStore,
};
use glint_schema::{
    ColorScheme, PackageKey, PackageKind, PackageOrigin, PackageRelease, Platform, Sha256Digest,
    parse_tokens,
};
use glint_storage::{GlintPaths, Storage};
use serde_json::{Value, json};

const TOKENS: &str = include_str!("../../../../tests/package-fixtures/tokens/base.json");

/// Remembers who watches, so a test can publish as the provider.
#[derive(Clone, Default)]
pub struct Watched(Rc<RefCell<Vec<Activation>>>);

impl Provider for Watched {
    type Lease = ();
    fn start(&mut self, activation: Activation) -> Result<(), ProviderError> {
        self.0.borrow_mut().push(activation);
        Ok(())
    }
}

/// The system behind the actions. Counts what was really done.
pub struct System {
    pub volume: Option<Volume>,
    pub done: Vec<String>,
}

impl BridgeHost for System {
    fn toggle_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.done.push(format!("toggle {id}"));
        Ok(())
    }
    fn show_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.done.push(format!("show {id}"));
        Ok(())
    }
    fn close_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.done.push(format!("close {id}"));
        Ok(())
    }
    fn set_audio(
        &mut self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, BridgeError> {
        let gone = || BridgeError::new(BridgeErrorKind::Unavailable, "no output device");
        let now = self.volume.ok_or_else(gone)?;
        self.done.push(format!("audio {percent:?} {muted:?}"));
        self.volume = Volume::new(
            percent.unwrap_or(now.percent()),
            muted.unwrap_or(now.muted()),
        );
        self.volume.ok_or_else(gone)
    }
    fn switch_workspace(&mut self, _: u32) -> Result<Workspaces, BridgeError> {
        unreachable!("no system of these tests has workspaces")
    }
    fn set_brightness(&mut self, percent: u8) -> Result<Brightness, BridgeError> {
        self.done.push(format!("brightness {percent}"));
        Ok(Brightness::new(percent).unwrap())
    }
    fn shut_down(&mut self, restart: bool) -> Result<(), BridgeError> {
        self.done.push(format!("shut down, restart {restart}"));
        Ok(())
    }
}

pub fn ids(ids: &[&str]) -> BTreeSet<CapabilityId> {
    ids.iter()
        .map(|id| CapabilityId::parse(id).unwrap())
        .collect()
}

/// The page of an installed release with this ID. The digest follows from ID and
/// version, as for a real package.
pub fn scope(id: &str, version: &str, declared: &[&str], granted: &[&str]) -> PageScope {
    let mut bytes = [0_u8; 32];
    for (at, byte) in id.bytes().chain(version.bytes()).enumerate() {
        bytes[at % 32] = bytes[at % 32].wrapping_mul(31).wrapping_add(byte);
    }
    PageScope {
        release: PackageRelease::new(
            PackageKey::new(PackageKind::Theme, id).unwrap(),
            PackageOrigin::local(),
            version.parse().unwrap(),
            Sha256Digest::from_bytes(bytes),
        ),
        surfaces: ["launcher".to_owned(), "panel".to_owned()].into(),
        declared: ids(declared),
        granted: ids(granted),
        tokens: parse_tokens(TOKENS).unwrap(),
        context: RenderContext {
            platform: Platform::Linux,
            scale: 1.25,
            bounds: Bounds {
                x: -20,
                y: 0,
                width: 640,
                height: 48,
            },
            reduced_motion: true,
            locale: "en-IN".into(),
            scheme: ColorScheme::Dark,
        },
    }
}

pub struct Page {
    pub id: PageId,
    pub token: String,
}

pub struct Rig {
    pub bridge: Bridge<Watched>,
    pub system: System,
    pub now: Instant,
    pub paths: GlintPaths,
    watched: Watched,
    capabilities: MockAdapter,
    service: CapabilityService<MockAdapter>,
    requests: u32,
    _tmp: tempfile::TempDir,
}

impl Rig {
    /// A system on which exactly these capabilities work.
    pub fn new(supported: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
        let watched = Watched::default();
        let capabilities = MockAdapter::new("fixture");
        let events = EventBus::new(watched.clone(), NonZeroUsize::new(8).unwrap());
        let settings = SettingsStore::new(Storage::open(&paths).unwrap());
        let mut rig = Self {
            bridge: Bridge::new(events, settings),
            system: System {
                volume: Volume::new(40, false),
                done: Vec::new(),
            },
            now: Instant::now(),
            paths,
            watched,
            service: CapabilityService::new(capabilities.clone()),
            capabilities,
            requests: 0,
            _tmp: tmp,
        };
        for id in supported {
            rig.set(id, Availability::Supported);
        }
        rig
    }

    pub fn set(&mut self, id: &str, availability: Availability) {
        self.capabilities.set(Capability::new(
            CapabilityId::parse(id).unwrap(),
            availability,
            IntegrationEffect::GlintOwnedUi,
        ));
        self.service.refresh().unwrap();
        self.bridge
            .set_capabilities(self.service.snapshot().clone());
    }

    pub fn open(&mut self, scope: PageScope) -> Page {
        let (id, script) = self.bridge.open(scope, self.now).unwrap();
        let token = script.split("let token = '").nth(1).unwrap();
        let token = token.split('\'').next().unwrap().to_owned();
        assert_eq!(token.len(), 32);
        Page { id, token }
    }

    pub fn wait(&mut self, time: Duration) {
        self.now += time;
    }

    /// Posts a text from the page's webview, whatever it is.
    pub fn post(&mut self, page: PageId, text: &str) -> Option<Value> {
        self.bridge
            .receive(page, text, &mut self.system, self.now)
            .map(|answer| serde_json::from_str(&answer).unwrap())
    }

    /// Sends `method` with a token from a page's webview.
    pub fn send(&mut self, page: PageId, token: &str, method: &str, params: Value) -> Value {
        self.requests += 1;
        let request = json!({
            "version": 1,
            "requestId": format!("sdk-{}", self.requests),
            "method": method,
            "params": params,
        });
        let answer = self
            .post(page, &format!("glint.bridge {token} {request}"))
            .expect("an answer");
        assert_eq!(answer["requestId"], request["requestId"]);
        assert_eq!(answer["version"], 1);
        answer
    }

    pub fn call(&mut self, page: &Page, method: &str, params: Value) -> Value {
        self.send(page.id, &page.token, method, params)
    }

    /// Publishes a reading as its provider.
    pub fn publish(&mut self, event: SystemEvent) {
        let watched = self.watched.0.borrow();
        let activation = watched
            .iter()
            .rfind(|activation| activation.topic() == event.topic())
            .expect("nobody watches this topic");
        self.bridge.events().publish(activation, event).unwrap();
    }

    pub fn poll(&mut self) -> Vec<Outgoing> {
        self.bridge.poll(self.now)
    }

    /// The JSON messages for a page since the last call.
    pub fn messages(&mut self, page: &Page) -> Vec<Value> {
        self.poll()
            .into_iter()
            .filter(|(id, text)| *id == page.id && !text.starts_with("glint.token "))
            .map(|(_, text)| serde_json::from_str(&text).unwrap())
            .collect()
    }
}

/// The error kind of an answer; panics on success.
pub fn refused(answer: &Value) -> &str {
    assert_eq!(answer["ok"], false, "{answer}");
    answer["error"]["kind"].as_str().unwrap()
}
