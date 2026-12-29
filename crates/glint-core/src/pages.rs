//! The open theme pages of the shell's surfaces (WIN-004).
//!
//! A host's windows live on a thread of their own and report what happens
//! there. This is the other end, on the core's thread: it gives each window its
//! document, answers what the page asks through the bridge (RND-003), and
//! decides what happens after a page's process died (RND-004).

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use glint_daemon::CapabilityReport;
use glint_events::{EventBus, Volume, Workspaces};
use glint_platform::{
    Accessibility, Capability, CapabilityAdapter, CapabilityError, CapabilityService,
};
use glint_renderer::bridge::{
    Bridge, BridgeError, BridgeErrorKind, BridgeHost, PageId, PageScope, SettingsStore,
};
use glint_renderer::{RecoveryAction, RendererSupervisor};
use glint_shell::{BackendError, BackendErrorKind, ShellService};
use glint_storage::Storage;
use glint_surfaces::RenderContext;
use glint_system::native::{NativeSystem, Reading, SystemBackend};

/// Readings a page may leave unread before it gets one snapshot instead.
const QUEUE: NonZeroUsize = NonZeroUsize::new(64).unwrap();

/// A page that asks for new documents all the time gets this many at most.
const RELOAD_PAUSE: Duration = Duration::from_millis(500);

/// Something the core has to say or do about a page.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PageNote {
    /// The page could not be shown or its process died.
    Failed {
        /// The surface.
        surface: String,
        /// Why, and what happens next.
        message: String,
    },
    /// This theme's page keeps crashing: turn safe mode on.
    SafeMode,
}

enum State {
    /// A document is loaded or on its way.
    Open(PageId),
    /// Loads at this time.
    Waiting(Instant),
    /// Crashed too often.
    Stopped,
}

struct Window {
    state: State,
    context: RenderContext,
    loaded: Option<Instant>,
}

pub(crate) struct Pages {
    bridge: Bridge<NativeSystem>,
    readings: Receiver<Reading>,
    system: Arc<dyn SystemBackend>,
    supervisor: RendererSupervisor,
    windows: BTreeMap<String, Window>,
}

impl Pages {
    pub(crate) fn new(
        system: Arc<dyn SystemBackend>,
        storage: Storage,
        capabilities: &CapabilityReport,
        crash_limit: u32,
    ) -> Self {
        let (provider, readings) = NativeSystem::new(system.clone());
        let bus = EventBus::new(provider, QUEUE);
        let mut pages = Self {
            bridge: Bridge::new(bus, SettingsStore::new(storage)),
            readings,
            system,
            supervisor: RendererSupervisor::new(crash_limit),
            windows: BTreeMap::new(),
        };
        pages.set_capabilities(capabilities);
        pages
    }

    /// What the system offers now.
    pub(crate) fn set_capabilities(&mut self, report: &CapabilityReport) {
        struct Reported<'a>(&'a CapabilityReport);
        impl CapabilityAdapter for Reported<'_> {
            fn name(&self) -> &str {
                &self.0.adapter
            }
            fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
                match &self.0.adapter_error {
                    Some(error) => Err(error.clone()),
                    None => Ok(self.0.capabilities.clone()),
                }
            }
            fn accessibility(&self) -> Accessibility {
                self.0.accessibility
            }
        }
        let mut service = CapabilityService::new(Reported(report));
        // A failure is in the snapshot: nothing is usable then.
        let _ = service.refresh();
        self.bridge.set_capabilities(service.snapshot().clone());
    }

    /// A window needs a document.
    pub(crate) fn wanted<S: ShellService>(
        &mut self,
        page: String,
        context: RenderContext,
        shell: &mut S,
        now: Instant,
    ) -> Option<PageNote> {
        let window = self.windows.entry(page.clone()).or_insert(Window {
            state: State::Waiting(now),
            context: context.clone(),
            loaded: None,
        });
        window.context = context;
        match window.state {
            State::Stopped => return None,
            // The crash decides when.
            State::Waiting(at) if at > now => return None,
            _ => {}
        }
        match window.loaded.map(|loaded| loaded + RELOAD_PAUSE) {
            Some(due) if due > now => {
                self.leave(&page, State::Waiting(due));
                None
            }
            _ => self.load(&page, shell, now),
        }
    }

    /// The window is gone.
    pub(crate) fn closed(&mut self, page: &str) {
        self.supervisor.forget(page);
        if let Some(window) = self.windows.remove(page)
            && let State::Open(id) = window.state
        {
            self.bridge.close(id);
        }
    }

    /// The page's process died, or was given up because it hangs.
    pub(crate) fn crashed<S: ShellService>(
        &mut self,
        page: &str,
        reason: &str,
        shell: &mut S,
        now: Instant,
    ) -> Vec<PageNote> {
        let Some((surface, is_default)) = shell
            .page(page)
            .map(|(id, content)| (id.to_owned(), content.is_bundled()))
        else {
            return Vec::new();
        };
        let failed = |then: &str| PageNote::Failed {
            surface: surface.clone(),
            message: format!("its page stopped ({reason}); {then}"),
        };
        match self.supervisor.on_crash(page, now) {
            RecoveryAction::Restart { after } => {
                self.leave(page, State::Waiting(now + after));
                vec![failed("loading it again")]
            }
            action => {
                self.leave(page, State::Stopped);
                let _ = shell.hide_surface(&surface);
                if action == RecoveryAction::SafeMode && !is_default {
                    vec![
                        failed("it keeps doing that, so the default theme comes back"),
                        PageNote::SafeMode,
                    ]
                } else {
                    vec![failed("it keeps doing that, so the surface stays closed")]
                }
            }
        }
    }

    /// A page posted a text.
    pub(crate) fn message<S: ShellService>(
        &mut self,
        page: &str,
        text: &str,
        shell: &mut S,
        now: Instant,
    ) {
        let Some(Window {
            state: State::Open(id),
            ..
        }) = self.windows.get(page)
        else {
            return;
        };
        let mut host = Host {
            shell: &mut *shell,
            system: &*self.system,
        };
        if let Some(answer) = self.bridge.receive(*id, text, &mut host, now) {
            shell.post(page, answer);
        }
    }

    /// Loads what is due and gives the pages what they have to know.
    pub(crate) fn tick<S: ShellService>(&mut self, shell: &mut S, now: Instant) -> Vec<PageNote> {
        let due: Vec<String> = self
            .windows
            .iter()
            .filter(|(_, window)| matches!(window.state, State::Waiting(at) if at <= now))
            .map(|(page, _)| page.clone())
            .collect();
        let notes = due
            .iter()
            .filter_map(|page| self.load(page, shell, now))
            .collect();
        while let Ok(reading) = self.readings.try_recv() {
            // A topic without a reading loses its capability at the next
            // refresh, which tells the pages.
            let _ = reading.publish(self.bridge.events());
        }
        for (id, text) in self.bridge.poll(now) {
            let page = self
                .windows
                .iter()
                .find(|(_, window)| matches!(window.state, State::Open(open) if open == id));
            if let Some((page, _)) = page {
                shell.post(page, text);
            }
        }
        notes
    }

    fn load<S: ShellService>(
        &mut self,
        page: &str,
        shell: &mut S,
        now: Instant,
    ) -> Option<PageNote> {
        let (surface, content) = shell.page(page)?;
        let surface = surface.to_owned();
        let failed = |message: String| Some(PageNote::Failed { surface, message });
        let context = self.windows.get(page)?.context.clone();
        let scope = PageScope {
            release: content.release.clone(),
            surfaces: content.surfaces.clone(),
            declared: content.declared.clone(),
            granted: content.granted.clone(),
            tokens: content.tokens.clone(),
            context,
        };
        let (id, script) = match self.bridge.open(scope, now) {
            Ok(opened) => opened,
            Err(error) => return failed(error.message),
        };
        self.leave(page, State::Open(id));
        if let Some(window) = self.windows.get_mut(page) {
            window.loaded = Some(now);
        }
        match shell.load_page(page, &script) {
            Ok(()) => None,
            Err(error) => failed(error.to_string()),
        }
    }

    /// The old document's token and subscriptions end with its state.
    fn leave(&mut self, page: &str, state: State) {
        if let Some(window) = self.windows.get_mut(page)
            && let State::Open(id) = std::mem::replace(&mut window.state, state)
        {
            self.bridge.close(id);
        }
    }
}

/// What a page may have the core do, once the bridge has checked it.
struct Host<'a, S> {
    shell: &'a mut S,
    system: &'a dyn SystemBackend,
}

impl<S: ShellService> BridgeHost for Host<'_, S> {
    fn toggle_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.shell.toggle_surface(id).map_err(surface_error)
    }

    fn show_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.shell.show_surface(id).map_err(surface_error)
    }

    fn close_surface(&mut self, id: &str) -> Result<(), BridgeError> {
        self.shell.hide_surface(id).map_err(surface_error)
    }

    fn set_audio(
        &mut self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, BridgeError> {
        self.system
            .set_volume(percent, muted)
            .map_err(|error| system_error(&error))
    }

    fn switch_workspace(&mut self, _index: u32) -> Result<Workspaces, BridgeError> {
        Err(BridgeError::new(
            BridgeErrorKind::Unsupported,
            "this host cannot switch workspaces",
        ))
    }
}

fn surface_error(error: BackendError) -> BridgeError {
    let kind = match error.kind {
        BackendErrorKind::Unsupported => BridgeErrorKind::Unsupported,
        BackendErrorKind::PermissionDenied => BridgeErrorKind::PermissionDenied,
        BackendErrorKind::Unavailable => BridgeErrorKind::Unavailable,
        BackendErrorKind::Timeout => BridgeErrorKind::Timeout,
        _ => BridgeErrorKind::Failure,
    };
    BridgeError::new(kind, error.message)
}

fn system_error(error: &CapabilityError) -> BridgeError {
    use glint_platform::ErrorCategory;
    let kind = match error.category() {
        ErrorCategory::Unsupported => BridgeErrorKind::Unsupported,
        ErrorCategory::Permission => BridgeErrorKind::PermissionDenied,
        ErrorCategory::Unavailable => BridgeErrorKind::Unavailable,
        ErrorCategory::Timeout => BridgeErrorKind::Timeout,
        _ => BridgeErrorKind::Failure,
    };
    BridgeError::new(kind, error.message())
}
