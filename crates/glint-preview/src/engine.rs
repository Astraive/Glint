//! The one thread that holds the simulated desktops and the bridge.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use glint_events::{
    Activation, Brightness, EventBus, Provider, ProviderError, Subscription, SystemEvent, Topic,
    Volume, Workspaces,
};
use glint_platform::{Accessibility, CapabilitySnapshot};
use glint_renderer::bridge::{
    Bounds, Bridge, BridgeError, BridgeErrorKind, BridgeHost, PageId, PageScope, RenderContext,
    SettingsStore,
};
use glint_renderer::{
    AssetResponse, RecoveryAction, RendererSupervisor, VIOLATION_REPORTER, WEBRTC_REMOVER,
    WEBVIEW_PORT,
};
use glint_schema::{ColorScheme, Sha256Digest};
use glint_storage::{GlintPaths, Storage};
use glint_surfaces::DismissTrigger;
use glint_system::mock::Fixture;
use serde_json::{Value, json};

use crate::desktop::{Disabled, Frame, monitors_json, plan, warnings};
use crate::server;
use crate::theme::Theme;
use crate::{DISCLAIMER, Monitor, PROFILES, PlatformProfile, PreviewError};

/// Crashes until a desktop shows the default theme, as in the core's bundled
/// configuration (`shell.safe_mode_after_crashes`).
const CRASH_LIMIT: u32 = 5;
/// How often the engine looks at the clock.
const TICK: Duration = Duration::from_millis(50);
/// Most lines about crashes that are kept.
const MAX_NOTES: usize = 20;
/// Runs in every theme page before the theme; `ORIGIN` and `SCRIPTS` are replaced.
const FRAME_SCRIPT: &str = include_str!("stage/frame.js");

/// What happens when a theme asks to change the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Actions {
    /// It is refused, and the refusal is shown.
    #[default]
    Refuse,
    /// The made-up reading changes, so a control can be tried. The computer is
    /// not touched.
    Simulate,
}

/// The made-up system behind a preview.
#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityFixture {
    /// What the platform offers.
    pub platform: &'static PlatformProfile,
    /// The monitors, the primary one first.
    pub monitors: Vec<Monitor>,
    /// What happens to native actions.
    pub actions: Actions,
}

impl Default for CapabilityFixture {
    fn default() -> Self {
        Self {
            platform: &PROFILES[0],
            monitors: vec![Monitor::default()],
            actions: Actions::Refuse,
        }
    }
}

/// A running preview. Dropping it closes its address.
pub struct Preview {
    engine: EngineHandle,
    url: String,
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Preview {
    /// Show one theme, or several side by side.
    ///
    /// # Errors
    ///
    /// [`PreviewError`] when the default theme, a temporary folder or the
    /// address cannot be opened.
    pub fn start(themes: Vec<Theme>, fixture: CapabilityFixture) -> Result<Self, PreviewError> {
        let folder = tempfile::tempdir()?;
        let default = Theme::bundled(folder.path())?;
        let no_database = |error: glint_storage::StorageError| {
            PreviewError::Content(format!("the settings of the preview: {error}"))
        };
        // Settings that a theme keeps last as long as the preview.
        let paths = GlintPaths::under_root(folder.path().join("home")).map_err(no_database)?;
        let storage = Storage::open(&paths).map_err(no_database)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let key = random_key()?;

        let (calls, inbox) = mpsc::channel::<Work>();
        let engine = thread::spawn(move || {
            // Dropped last: the engine's files are in it.
            let _folder = folder;
            let mut engine = Engine::new(themes, default, fixture, storage, address.port());
            loop {
                match inbox.recv_timeout(TICK) {
                    Ok(work) => work(&mut engine),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                engine.tick(Instant::now());
            }
        });
        let handle = EngineHandle { calls };
        let stop = Arc::new(AtomicBool::new(false));
        let server = {
            let (handle, stop, key) = (handle.clone(), stop.clone(), key.clone());
            thread::spawn(move || server::serve(&listener, &key, &handle, &stop))
        };
        Ok(Self {
            engine: handle,
            url: format!("http://{address}/{key}/"),
            address,
            stop,
            threads: vec![server, engine],
        })
    }

    /// The address to open. Whoever knows it can see and use the preview, but
    /// only on this computer.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Show a new state of the first theme. Only the surfaces that changed are
    /// loaded again; they are returned.
    pub fn replace(&self, theme: Theme) -> Vec<String> {
        self.engine
            .ask(move |engine| engine.replace(theme))
            .unwrap_or_default()
    }

    /// The theme cannot be shown as it is now. What was shown before stays, with
    /// this beside it.
    pub fn show_problem(&self, code: &str, pointer: Option<&str>, message: &str) {
        let problem = json!({ "code": code, "pointer": pointer, "message": message });
        self.engine.ask(move |engine| {
            engine.problem = problem;
            engine.revision += 1;
        });
    }

    /// Pretend to be on another platform. Every surface is loaded again.
    pub fn set_platform(&self, platform: &'static PlatformProfile) {
        self.engine.ask(move |engine| engine.set_platform(platform));
    }

    /// Show a surface of every theme, or hide it if it is there.
    pub fn toggle(&self, surface: String) {
        self.engine.ask(move |engine| {
            let shown = engine
                .desktops
                .iter()
                .flat_map(|desktop| &desktop.frames)
                .any(|frame| frame.surface == surface && frame.shown);
            for desktop in 0..engine.desktops.len() {
                engine.show(desktop, &surface, Some(!shown));
            }
        });
    }

    /// Everything the stage shows, for another view of it.
    pub fn state(&self) -> Value {
        self.engine.ask(|engine| engine.state()).unwrap_or_default()
    }

    /// Whether somebody looks at it.
    pub fn is_open(&self) -> bool {
        self.engine
            .ask(|engine| engine.stage.is_some())
            .unwrap_or_default()
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the listener, which holds a handle; the engine ends with the last.
        drop(TcpStream::connect(self.address));
        let (calls, _) = mpsc::channel();
        self.engine.ask(|engine| engine.stage = None);
        self.engine = EngineHandle { calls };
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn random_key() -> Result<String, PreviewError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| PreviewError::Content(format!("no random numbers: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

type Work = Box<dyn FnOnce(&mut Engine) + Send>;

/// Sends work to the engine's thread.
#[derive(Clone)]
pub(crate) struct EngineHandle {
    calls: Sender<Work>,
}

impl EngineHandle {
    /// Do `work` there and wait for what it returns; `None` when it is gone.
    pub(crate) fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Option<T> {
        let (reply, answer) = mpsc::channel();
        let work: Work = Box::new(move |engine| {
            let _ = reply.send(work(engine));
        });
        self.calls.send(work).ok()?;
        answer.recv().ok()
    }
}

/// The host name of a release, from the one of a frame.
fn release_host(host: &str) -> &str {
    host.split_once('-').map_or(host, |(release, _)| release)
}

/// Starts nothing: it only remembers for which topic somebody listens.
#[derive(Clone, Default)]
struct Simulated(Rc<RefCell<BTreeMap<Topic, Activation>>>);

impl Provider for Simulated {
    type Lease = ();
    fn start(&mut self, activation: Activation) -> Result<(), ProviderError> {
        self.0.borrow_mut().insert(activation.topic(), activation);
        Ok(())
    }
}

/// What a page asked of the system. Nothing here can reach one.
struct SimulatedHost {
    actions: Actions,
    volume: Option<Volume>,
    workspaces: Option<Workspaces>,
    /// Surfaces to show, hide or (`None`) toggle.
    surfaces: Vec<(String, Option<bool>)>,
    readings: Vec<SystemEvent>,
}

impl SimulatedHost {
    fn simulated(&self) -> Result<(), BridgeError> {
        match self.actions {
            Actions::Simulate => Ok(()),
            Actions::Refuse => Err(BridgeError::new(
                BridgeErrorKind::PermissionDenied,
                "this is a preview; it changes nothing on this computer",
            )),
        }
    }
}

fn no_reading() -> BridgeError {
    BridgeError::new(
        BridgeErrorKind::Unavailable,
        "the simulation has no such value",
    )
}

impl BridgeHost for SimulatedHost {
    fn toggle_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.surfaces.push((id.to_owned(), None));
        Ok(())
    }

    fn show_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.surfaces.push((id.to_owned(), Some(true)));
        Ok(())
    }

    fn close_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.surfaces.push((id.to_owned(), Some(false)));
        Ok(())
    }

    fn set_audio(
        &mut self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, BridgeError> {
        self.simulated()?;
        let now = self.volume.ok_or_else(no_reading)?;
        let volume = Volume::new(
            percent.unwrap_or(now.percent()),
            muted.unwrap_or(now.muted()),
        )
        .ok_or_else(no_reading)?;
        self.readings.push(SystemEvent::Volume(volume));
        Ok(volume)
    }

    fn switch_workspace(&mut self, index: u32) -> Result<Workspaces, BridgeError> {
        self.simulated()?;
        let now = self.workspaces.ok_or_else(no_reading)?;
        let workspaces = Workspaces::new(index, now.count()).ok_or_else(no_reading)?;
        self.readings.push(SystemEvent::Workspaces(workspaces));
        Ok(workspaces)
    }

    fn set_brightness(&mut self, percent: u8) -> Result<Brightness, BridgeError> {
        self.simulated()?;
        let brightness = Brightness::new(percent).ok_or_else(no_reading)?;
        self.readings.push(SystemEvent::Brightness(brightness));
        Ok(brightness)
    }

    /// The simulated computer has nothing that sleeps, so the theme is told that it
    /// worked and that is all. The same for shutting down.
    fn sleep(&mut self) -> Result<(), BridgeError> {
        self.simulated()
    }

    fn shut_down(&mut self, _restart: bool) -> Result<(), BridgeError> {
        self.simulated()
    }
}

struct Desktop {
    theme: Theme,
    /// Earlier states of the theme that a surface which did not change still shows.
    before: Vec<Theme>,
    /// What the bridge takes for the release. It stays while the theme is edited,
    /// so surfaces keep talking to each other when one of them is loaded again.
    identity: Sha256Digest,
    frames: Vec<Frame>,
    disabled: Vec<Disabled>,
    supervisor: RendererSupervisor,
    restarts: Vec<(String, Instant)>,
    /// The default theme is shown, because the theme kept crashing.
    safe_mode: bool,
}

pub(crate) struct Engine {
    bridge: Bridge<Simulated>,
    provider: Simulated,
    /// Keeps every topic running, so a page finds a reading at once.
    _watched: Option<Subscription<()>>,
    fixture: CapabilityFixture,
    capabilities: CapabilitySnapshot,
    readings: BTreeMap<Topic, SystemEvent>,
    script: Vec<SystemEvent>,
    step: usize,
    desktops: Vec<Desktop>,
    default: Theme,
    port: u16,
    next_frame: u64,
    revision: u64,
    problem: Value,
    notes: Vec<String>,
    stage: Option<Sender<String>>,
    sent: Value,
    /// What the person asked their system for, or tries out on the stage.
    needs: Accessibility,
    scheme: ColorScheme,
}

impl Engine {
    fn new(
        themes: Vec<Theme>,
        default: Theme,
        fixture: CapabilityFixture,
        storage: Storage,
        port: u16,
    ) -> Self {
        let provider = Simulated::default();
        let events = EventBus::new(
            provider.clone(),
            NonZeroUsize::new(64).unwrap_or(NonZeroUsize::MIN),
        );
        let mut bridge = Bridge::new(events, SettingsStore::new(storage));
        let watched = bridge.events().subscribe([
            Topic::Audio,
            Topic::Battery,
            Topic::Brightness,
            Topic::Clock,
            Topic::Network,
            Topic::Workspaces,
        ]);
        let mut engine = Self {
            bridge,
            provider,
            _watched: watched.ok().map(|(_, subscription)| subscription),
            capabilities: fixture.platform.capabilities(),
            fixture,
            readings: BTreeMap::new(),
            script: Brightness::new(60)
                .map(SystemEvent::Brightness)
                .into_iter()
                .chain(Fixture::demo().readings())
                .collect(),
            step: 0,
            desktops: themes
                .into_iter()
                .map(|theme| Desktop {
                    identity: theme.release.digest.clone(),
                    theme,
                    before: Vec::new(),
                    frames: Vec::new(),
                    disabled: Vec::new(),
                    supervisor: RendererSupervisor::new(CRASH_LIMIT),
                    restarts: Vec::new(),
                    safe_mode: false,
                })
                .collect(),
            default,
            port,
            next_frame: 0,
            revision: 0,
            problem: Value::Null,
            notes: Vec::new(),
            stage: None,
            sent: Value::Null,
            needs: Accessibility::default(),
            scheme: ColorScheme::Dark,
        };
        // The first reading of every topic is how the simulated day starts.
        while engine.step < engine.script.len()
            && !engine
                .readings
                .contains_key(&engine.script[engine.step].topic())
        {
            engine.next_reading();
        }
        engine.set_platform(engine.fixture.platform);
        engine
    }

    fn publish(&mut self, reading: SystemEvent) {
        let topic = reading.topic();
        let activation = self.provider.0.borrow().get(&topic).cloned();
        if let Some(activation) = activation
            && self.bridge.events().publish(&activation, reading).is_ok()
        {
            self.readings.insert(topic, reading);
        }
    }

    /// The next made-up reading, from the start again after the last.
    pub(crate) fn next_reading(&mut self) {
        let reading = self.script[self.step % self.script.len()];
        self.step += 1;
        self.publish(reading);
    }

    pub(crate) fn set_actions(&mut self, simulate: bool) {
        self.fixture.actions = if simulate {
            Actions::Simulate
        } else {
            Actions::Refuse
        };
    }

    /// Pretend that the person has these accessibility settings. Open pages follow;
    /// another size of text is another place for each of them, so they load again.
    pub(crate) fn set_needs(&mut self, needs: Accessibility) {
        let resized = needs.text_percent != self.needs.text_percent;
        self.needs = needs;
        self.capabilities = self.capabilities.clone().with_accessibility(needs);
        self.bridge.set_capabilities(self.capabilities.clone());
        if resized {
            for index in 0..self.desktops.len() {
                self.lay_out(index, |_, _| false);
            }
        }
    }

    pub(crate) fn set_platform(&mut self, platform: &'static PlatformProfile) {
        self.fixture.platform = platform;
        self.capabilities = platform.capabilities();
        self.set_needs(self.needs);
        for index in 0..self.desktops.len() {
            self.lay_out(index, |_, _| false);
        }
    }

    /// Plan a desktop again. A frame that `keep` accepts, given its state before
    /// and after, stays as it is; every other surface is loaded afresh. Returns
    /// those.
    fn lay_out(&mut self, index: usize, keep: impl Fn(&Frame, &Frame) -> bool) -> Vec<String> {
        let desktop = &mut self.desktops[index];
        let theme = if desktop.safe_mode {
            &self.default
        } else {
            &desktop.theme
        };
        let planned = plan(theme, &self.capabilities, &self.fixture.monitors);
        desktop.disabled = planned.disabled;
        let mut old = std::mem::take(&mut desktop.frames);
        let mut loaded = Vec::new();
        for mut frame in planned.frames {
            let same =
                |other: &Frame| other.surface == frame.surface && other.monitor == frame.monitor;
            if let Some(at) = old.iter().position(same) {
                if keep(&old[at], &frame) {
                    desktop.frames.push(old.swap_remove(at));
                    continue;
                }
                frame.shown = old[at].shown;
            }
            self.next_frame += 1;
            frame.id = self.next_frame;
            if !loaded.contains(&frame.surface) {
                loaded.push(frame.surface.clone());
            }
            desktop.frames.push(frame);
        }
        for page in old.iter().filter_map(|frame| frame.page) {
            self.bridge.close(page);
        }
        desktop.restarts.clear();
        let used: BTreeSet<&str> = desktop
            .frames
            .iter()
            .map(|f| release_host(&f.host))
            .collect();
        desktop.before.retain(|theme| used.contains(theme.host()));
        loaded
    }

    fn replace(&mut self, theme: Theme) -> Vec<String> {
        self.problem = Value::Null;
        self.revision += 1;
        let Some(desktop) = self.desktops.first_mut() else {
            return Vec::new();
        };
        let was_safe = std::mem::take(&mut desktop.safe_mode);
        desktop.supervisor.presented(false);
        let before = std::mem::replace(&mut desktop.theme, theme);
        if before.host() != desktop.theme.host() {
            desktop.before.push(before);
        }
        self.lay_out(0, |old, new| {
            !was_safe
                && !old.closed
                && old.fingerprint == new.fingerprint
                && old.bounds == new.bounds
                && old.kind == new.kind
        })
    }

    fn frame(&self, id: u64) -> Option<(usize, usize)> {
        self.desktops.iter().enumerate().find_map(|(at, desktop)| {
            let frame = desktop.frames.iter().position(|frame| frame.id == id)?;
            Some((at, frame))
        })
    }

    fn frame_of(&self, page: PageId) -> Option<u64> {
        self.desktops
            .iter()
            .flat_map(|desktop| &desktop.frames)
            .find(|frame| frame.page == Some(page))
            .map(|frame| frame.id)
    }

    /// The theme that has this host name, among all that are shown.
    fn theme_of(&mut self, host: &str) -> Option<&mut Theme> {
        self.desktops
            .iter_mut()
            .flat_map(|desktop| std::iter::once(&mut desktop.theme).chain(&mut desktop.before))
            .chain(std::iter::once(&mut self.default))
            .find(|theme| theme.host() == release_host(host))
    }

    /// Answers a request on a theme's origin. `frame` is the frame that its
    /// address names.
    pub(crate) fn asset(&mut self, host: &str, path: &str, frame: Option<u64>) -> Asset {
        if path == SCRIPT_PATH {
            if let Some(script) = frame.and_then(|frame| self.open_document(host, frame)) {
                return Asset::Script(script);
            }
            // A page of the theme that is not the one of a frame, because the
            // theme went there. It gets no bridge, and no WebRTC either.
            return match self.theme_of(host) {
                Some(_) => Asset::Script(WEBRTC_REMOVER.to_owned()),
                None => Asset::Refused,
            };
        }
        let Some(theme) = self.theme_of(host) else {
            return Asset::Refused;
        };
        let mut answer = theme.respond(path);
        if answer.status == 200 && answer.content_type.starts_with("text/html") {
            answer.body = with_script(&answer.body, frame);
        }
        Asset::File(answer)
    }

    fn stage_origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// A document of a frame loads: it gets a page of its own on the bridge, and
    /// the one before is over.
    fn open_document(&mut self, host: &str, id: u64) -> Option<String> {
        let (at, index) = self.frame(id)?;
        let desktop = &self.desktops[at];
        let frame = desktop.frames[index].clone();
        if frame.host != host {
            return None;
        }
        let theme = if desktop.safe_mode {
            &self.default
        } else {
            &desktop.theme
        };
        let mut release = theme.release.clone();
        if !desktop.safe_mode {
            release.digest = desktop.identity.clone();
        }
        let declared = theme.declared();
        let round = |value: f64| value.round() as i64;
        let whole = |value: f64| u32::try_from(round(value)).unwrap_or_default();
        let place = |value: f64| i32::try_from(round(value)).unwrap_or_default();
        let scope = PageScope {
            release,
            surfaces: theme.surfaces.iter().map(|s| s.id.clone()).collect(),
            // Nobody is there to ask, so the preview takes every yes as given.
            granted: declared.clone(),
            declared,
            tokens: theme.tokens.clone(),
            context: RenderContext {
                platform: self.fixture.platform.platform,
                scale: frame.scale,
                bounds: Bounds {
                    x: place(frame.bounds.x),
                    y: place(frame.bounds.y),
                    width: whole(frame.bounds.width),
                    height: whole(frame.bounds.height),
                },
                // The capabilities say it, and an open page follows them.
                reduced_motion: false,
                locale: "en-US".into(),
                scheme: self.scheme,
            },
        };
        if let Some(page) = frame.page {
            self.bridge.close(page);
        }
        let (page, script) = self.bridge.open(scope, Instant::now()).ok()?;
        self.desktops[at].frames[index].page = Some(page);
        // The scripts look for the port of a webview; here it is the stage.
        let scripts = format!("{VIOLATION_REPORTER}\n{script}").replace(WEBVIEW_PORT, "glintStage");
        Some(
            FRAME_SCRIPT
                .replace("ORIGIN", &self.stage_origin())
                .replace("SCRIPTS", &format!("{WEBRTC_REMOVER}\n{scripts}")),
        )
    }

    /// A text that a frame's page posted, as the stage saw it arrive.
    pub(crate) fn message(&mut self, id: u64, text: &str) {
        let Some((at, index)) = self.frame(id) else {
            return;
        };
        let host = self.desktops[at].frames[index].host.clone();
        if self
            .theme_of(&host)
            .is_some_and(|theme| theme.observe(text))
        {
            return;
        }
        let Some(page) = self.desktops[at].frames[index].page else {
            return;
        };
        let volume = match self.readings.get(&Topic::Audio) {
            Some(SystemEvent::Volume(volume)) => Some(*volume),
            _ => None,
        };
        let workspaces = match self.readings.get(&Topic::Workspaces) {
            Some(SystemEvent::Workspaces(workspaces)) => Some(*workspaces),
            _ => None,
        };
        let mut system = SimulatedHost {
            actions: self.fixture.actions,
            volume,
            workspaces,
            surfaces: Vec::new(),
            readings: Vec::new(),
        };
        let answer = self.bridge.receive(page, text, &mut system, Instant::now());
        if let Some(answer) = answer {
            self.tell(id, &answer);
        }
        for reading in system.readings {
            self.publish(reading);
        }
        for (surface, shown) in system.surfaces {
            self.show(at, &surface, shown);
        }
    }

    /// The stage had no room for this many texts of its frames.
    pub(crate) fn dropped(&mut self, texts: u64) {
        self.bridge.overflowed(texts);
    }

    /// Show or hide a surface; `None` toggles it.
    pub(crate) fn show(&mut self, desktop: usize, surface: &str, shown: Option<bool>) {
        for frame in self
            .desktops
            .get_mut(desktop)
            .into_iter()
            .flat_map(|desktop| &mut desktop.frames)
            .filter(|frame| frame.surface == surface)
        {
            frame.shown = shown.unwrap_or(!frame.shown);
        }
    }

    /// Escape was pressed on a desktop, or somebody clicked beside every surface.
    pub(crate) fn dismiss(&mut self, desktop: usize, trigger: DismissTrigger) {
        for frame in self
            .desktops
            .get_mut(desktop)
            .into_iter()
            .flat_map(|desktop| &mut desktop.frames)
            .filter(|frame| frame.dismiss_on.contains(&trigger))
        {
            frame.shown = false;
        }
    }

    /// The renderer of a frame ended or stopped answering (RND-004).
    pub(crate) fn crashed(&mut self, id: u64, now: Instant) {
        let Some((at, index)) = self.frame(id) else {
            return;
        };
        let desktop = &mut self.desktops[at];
        // A surface on several monitors has a frame on each. They share one
        // process, so its death is reported for each of them. The first report
        // closes them all, and the others say nothing new.
        if desktop.frames[index].closed {
            return;
        }
        let surface = desktop.frames[index].surface.clone();
        for frame in &mut desktop.frames {
            if frame.surface == surface {
                frame.closed = true;
                if let Some(page) = frame.page.take() {
                    self.bridge.close(page);
                }
            }
        }
        let action = desktop.supervisor.on_crash(&surface, now);
        let count = desktop.supervisor.crashes(&surface);
        let consequence = match action {
            RecoveryAction::Restart { after } => {
                desktop.restarts.push((surface.clone(), now + after));
                format!("it loads again in {} ms", after.as_millis())
            }
            RecoveryAction::SafeMode => "safe mode: the default theme takes its place".to_owned(),
            _ => "it stays closed".to_owned(),
        };
        self.notes.push(format!(
            "{surface} stopped working ({count} times); {consequence}"
        ));
        if self.notes.len() > MAX_NOTES {
            self.notes.remove(0);
        }
        if action == RecoveryAction::SafeMode {
            let desktop = &mut self.desktops[at];
            desktop.safe_mode = true;
            desktop.supervisor.presented(true);
            self.lay_out(at, |_, _| false);
        }
    }

    /// Somebody opened the stage. Every page starts again there; an older window
    /// is told that it is over.
    pub(crate) fn open_stage(&mut self, stage: Sender<String>, needs: Accessibility, light: bool) {
        if let Some(before) = self.stage.replace(stage) {
            let _ = before.send(event("taken", &Value::Null));
        }
        self.set_needs(needs);
        self.scheme = if light {
            ColorScheme::Light
        } else {
            ColorScheme::Dark
        };
        for index in 0..self.desktops.len() {
            self.lay_out(index, |_, _| false);
        }
        self.sent = Value::Null;
    }

    fn tell(&mut self, frame: u64, text: &str) {
        self.send(event("frame", &json!({ "frame": frame, "text": text })));
    }

    fn send(&mut self, text: String) {
        if self
            .stage
            .as_ref()
            .is_some_and(|stage| stage.send(text).is_err())
        {
            self.stage = None;
        }
    }

    fn tick(&mut self, now: Instant) {
        for desktop in &mut self.desktops {
            let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut desktop.restarts)
                .into_iter()
                .partition(|(_, at)| *at <= now);
            desktop.restarts = waiting;
            for frame in &mut desktop.frames {
                if frame.closed && due.iter().any(|(surface, _)| *surface == frame.surface) {
                    self.next_frame += 1;
                    frame.id = self.next_frame;
                    // Another site, so another process: a page that hangs can
                    // hold the one of its site for good.
                    frame.host = format!("{}-{}", release_host(&frame.host), frame.id);
                    frame.closed = false;
                }
            }
        }
        for (page, text) in self.bridge.poll(now) {
            if let Some(frame) = self.frame_of(page) {
                self.tell(frame, &text);
            }
        }
        if self.stage.is_some() {
            let state = self.state();
            if state != self.sent {
                self.send(event("state", &state));
                self.sent = state;
            }
        }
    }

    pub(crate) fn state(&self) -> Value {
        let desktops: Vec<Value> = self
            .desktops
            .iter()
            .map(|desktop| self.desktop_json(desktop))
            .collect();
        let platforms: Vec<Value> = PROFILES
            .iter()
            .map(|profile| json!({ "id": profile.id, "name": profile.name }))
            .collect();
        let refusals = self
            .desktops
            .iter()
            .flat_map(|desktop| std::iter::once(&desktop.theme).chain(&desktop.before))
            .flat_map(|theme| theme.refusals().entries())
            .chain(self.bridge.refusals().entries());
        let refused: Vec<Value> = refusals
            .map(|refusal| {
                let what = Some(refusal.target.as_str()).filter(|target| !target.is_empty());
                json!({
                    "reason": refusal.reason.as_str(),
                    "what": what.unwrap_or("requests"),
                    "count": refusal.count,
                })
            })
            .collect();
        json!({
            "disclaimer": DISCLAIMER,
            "platform": self.fixture.platform.id,
            "platforms": platforms,
            "simulate": self.fixture.actions == Actions::Simulate,
            "needs": {
                "motion": self.needs.reduced_motion,
                "contrast": self.needs.more_contrast,
                "text": self.needs.text_percent,
            },
            "monitors": monitors_json(&self.fixture.monitors),
            "desktops": desktops,
            "problem": self.problem,
            "refused": refused,
            "notes": self.notes,
            "revision": self.revision,
        })
    }

    fn desktop_json(&self, desktop: &Desktop) -> Value {
        let frames: Vec<Value> = desktop
            .frames
            .iter()
            .map(|frame| {
                json!({
                    "id": frame.id,
                    "surface": frame.surface,
                    "url": format!(
                        "http://{}.localhost:{}/{}?frame={}",
                        frame.host, self.port, frame.path, frame.id
                    ),
                    "x": frame.bounds.x,
                    "y": frame.bounds.y,
                    "width": frame.bounds.width,
                    "height": frame.bounds.height,
                    "layer": frame.layer(),
                    "shown": frame.shown,
                    "closed": frame.closed,
                    "dismissible": !frame.dismiss_on.is_empty(),
                })
            })
            .collect();
        let disabled: Vec<Value> = desktop
            .disabled
            .iter()
            .map(|Disabled { surface, reason }| json!({ "surface": surface, "reason": reason }))
            .collect();
        json!({
            "title": desktop.theme.title(),
            "theme": desktop.theme.manifest.id,
            "safeMode": desktop.safe_mode,
            "frames": frames,
            "disabled": disabled,
            "warnings": warnings(&desktop.theme, &self.capabilities),
        })
    }
}

/// The path of the script every theme page runs first. A packaged file of this
/// name is never served.
pub(crate) const SCRIPT_PATH: &str = ".glint/frame.js";

/// The answer on a theme's origin.
pub(crate) enum Asset {
    /// Not this preview's.
    Refused,
    /// The host's script for one document.
    Script(String),
    /// A packaged file.
    File(AssetResponse),
}

/// The page with the host's script before everything else.
/// Every page of a theme starts with a script of Glint's: the one of its frame,
/// or without a frame the one that only takes WebRTC away.
fn with_script(page: &[u8], frame: Option<u64>) -> Vec<u8> {
    let query = frame.map_or_else(String::new, |frame| format!("?frame={frame}"));
    let script = format!("<script src=\"/{SCRIPT_PATH}{query}\"></script>");
    // After the doctype, or the page would be shown in quirks mode.
    let start = page.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let has_doctype = page[start..]
        .get(..9)
        .is_some_and(|text| text.eq_ignore_ascii_case(b"<!doctype"));
    let at = match page.iter().position(|b| *b == b'>') {
        Some(end) if has_doctype => end + 1,
        _ => 0,
    };
    [&page[..at], script.as_bytes(), &page[at..]].concat()
}

fn event(name: &str, data: &Value) -> String {
    // JSON text has no line break, which would end the event.
    format!("event: {name}\ndata: {data}\n\n")
}

#[cfg(test)]
mod tests {
    use super::with_script;

    #[test]
    fn the_script_comes_first_but_after_the_doctype() {
        let page = |text: &str| String::from_utf8(with_script(text.as_bytes(), Some(7))).unwrap();
        let script = "<script src=\"/.glint/frame.js?frame=7\"></script>";
        assert_eq!(
            page("\n<!DOCTYPE html><html>"),
            format!("\n<!DOCTYPE html>{script}<html>")
        );
        assert_eq!(page("<p>a</p>"), format!("{script}<p>a</p>"));
        assert_eq!(page(""), script);
    }
}
