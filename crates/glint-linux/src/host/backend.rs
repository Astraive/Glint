//! The surface backend and its GTK thread.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use glint_platform::{CapabilityError, PlatformSession};
use glint_renderer::{AssetOrigin, Engine, RendererPolicy};
use glint_schema::{ColorScheme, Platform};
use glint_surfaces::{
    BackendError, BackendErrorKind, BackendSurface, Bounds, DesktopContext, DisplayTopology,
    FullscreenApp, MonitorTarget, PlacementKind, RenderContext, ReservationObservation,
    ResolvedPlacement, SurfaceBackend, SurfaceContent, SurfaceDefinition, SurfaceEvent,
    SurfaceLayer,
};
use glint_system::native::Watch;
use gtk4::{gdk, gio, glib, prelude::*};
use webkit6::UserContentFilter;

use super::page::{self, Document};
use super::window::{self, Display, WindowEvents};
use super::{HostMode, HostPlan, PlacementMode, RUNNING, backend_error};
use crate::x11;

/// How long the core waits for the host. Its first web view takes seconds on a
/// cold machine.
const PATIENCE: Duration = Duration::from_secs(20);
/// Displays change several times in a row when one is connected.
const SETTLE: Duration = Duration::from_millis(250);

type Job = Box<dyn FnOnce(&mut Ui) + Send>;

/// The surfaces of one Linux session: GTK 4 windows with WebKitGTK pages, on a
/// thread of their own.
///
/// GTK belongs to one thread for the life of a process, so a process has one of
/// these at most. When the display server goes away, GTK ends the process.
pub struct LinuxSurfaces {
    plan: HostPlan,
    /// Why the engine may show the default theme only.
    bundled_only: Option<String>,
    jobs: Sender<Job>,
    events: Receiver<SurfaceEvent>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for LinuxSurfaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinuxSurfaces")
            .field("plan", &self.plan)
            .finish_non_exhaustive()
    }
}

impl LinuxSurfaces {
    /// Starts GTK in `session`, as `plan` says. Opens no window.
    ///
    /// # Errors
    ///
    /// Why the session cannot show surfaces: `unsupported` without a display or
    /// the engine, `timeout` when GTK does not start.
    pub fn start(plan: HostPlan, session: &PlatformSession) -> Result<Self, BackendError> {
        let display = session.variable("DISPLAY").map(str::to_owned);
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (events, received) = mpsc::channel();
        let (started, answer) = mpsc::channel();
        let for_thread = plan.clone();
        let thread = thread::Builder::new()
            .name("glint-surfaces".to_owned())
            .spawn(move || match Ui::new(for_thread, display, events) {
                Ok(ui) => {
                    let _ = started.send(Ok(outdated_engine()));
                    ui.run(&inbox);
                }
                Err(failure) => {
                    let _ = started.send(Err(failure));
                }
            })
            .map_err(|error| failed(error.to_string()))?;
        match answer.recv_timeout(PATIENCE) {
            Ok(Ok(bundled_only)) => {
                let _ = RUNNING.set(plan.clone());
                Ok(Self {
                    plan,
                    bundled_only,
                    jobs,
                    events: received,
                    thread: Some(thread),
                })
            }
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Err(BackendError::new(
                BackendErrorKind::Timeout,
                "GTK does not start",
            )),
            Err(RecvTimeoutError::Disconnected) => Err(failed("GTK ended while it started")),
        }
    }

    /// What this host does in its session, and why not more.
    pub fn plan(&self) -> &HostPlan {
        &self.plan
    }

    fn send(&self, job: impl FnOnce(&mut Ui) + Send + 'static) -> bool {
        let sent = self.jobs.send(Box::new(job)).is_ok();
        glib::MainContext::default().wakeup();
        sent
    }

    /// Has the GTK thread do `job` and waits for it.
    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Ui) -> Result<T, BackendError> + Send + 'static,
    ) -> Result<T, BackendError> {
        let (reply, answer) = mpsc::channel();
        let given_up = Arc::new(AtomicBool::new(false));
        let late = given_up.clone();
        let sent = self.send(move |ui| {
            // Nobody waits any more, and nobody would know of the result.
            if !late.load(Ordering::SeqCst) {
                let _ = reply.send(job(ui));
            }
        });
        if !sent {
            return Err(gone());
        }
        match answer.recv_timeout(PATIENCE) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                given_up.store(true, Ordering::SeqCst);
                Err(BackendError::new(
                    BackendErrorKind::Timeout,
                    "the window host does not answer",
                ))
            }
            Err(RecvTimeoutError::Disconnected) => Err(gone()),
        }
    }
}

/// On the GTK thread: whether WebKitGTK is too old for other people's themes.
fn outdated_engine() -> Option<String> {
    let version = format!(
        "{}.{}.{}",
        webkit6::functions::major_version(),
        webkit6::functions::minor_version(),
        webkit6::functions::micro_version()
    );
    let checked = Engine::WebKitGtk.check(&version);
    checked.err().map(|outdated| outdated.to_string())
}

fn failed(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorKind::Failure, message)
}

fn gone() -> BackendError {
    BackendError::new(BackendErrorKind::Unavailable, "the window host has ended")
}

impl Drop for LinuxSurfaces {
    fn drop(&mut self) {
        self.send(|ui| ui.stopped = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl SurfaceBackend for LinuxSurfaces {
    fn name(&self) -> &str {
        self.plan.name()
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        self.plan.placement(kind) != PlacementMode::Unsupported
    }

    fn marks_surfaces(&self) -> bool {
        true
    }

    fn observe_reservation(
        &self,
        definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        let edge = window::edge(definition.placement.anchor);
        self.ask(move |ui| ui.observe_reservation(edge))
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&Arc<SurfaceContent>>,
    ) -> Result<(), BackendError> {
        self.check_placement(definition.placement.kind)?;
        let content = content
            .cloned()
            .ok_or_else(|| failed("nobody said which package its page is in"))?;
        if let Some(reason) = &self.bundled_only
            && !content.is_bundled()
        {
            return Err(BackendError::new(
                BackendErrorKind::Unsupported,
                reason.clone(),
            ));
        }
        let definition = definition.clone();
        self.ask(move |ui| ui.create(definition, layer, content))
    }

    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError> {
        let id = id.to_owned();
        self.ask(move |ui| ui.show(&id)).map(BackendSurface::new)
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        let id = id.to_owned();
        self.ask(move |ui| ui.hide(&id))
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        let id = id.to_owned();
        self.ask(move |ui| {
            let surface = ui.surfaces.remove(&id).ok_or_else(|| unknown(&id))?;
            ui.close(surface.windows);
            Ok(())
        })
    }

    fn events(&mut self) -> Vec<SurfaceEvent> {
        self.events.try_iter().collect()
    }

    fn bundled_only(&self) -> Option<String> {
        self.bundled_only.clone()
    }

    fn load(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        let (page, script) = (page.to_owned(), script.to_owned());
        self.ask(move |ui| ui.load(&page, &script))
    }

    fn post(&mut self, page: &str, text: String) {
        let page = page.to_owned();
        self.send(move |ui| {
            if let Some((surface, window)) = ui.window(&page) {
                window.document.deliver(&text);
                surface
                    .expiry
                    .restart(&surface.definition, &page, &ui.shared);
            }
        });
    }
}

/// Where the callbacks of GTK and WebKit report.
struct Shared {
    events: Sender<SurfaceEvent>,
    /// The displays changed and have to be looked at again.
    displays: Cell<bool>,
    /// A display came or went, and took its windows with it.
    replaced: Cell<bool>,
}

impl Shared {
    fn emit(&self, event: SurfaceEvent) {
        // The core may be gone already.
        let _ = self.events.send(event);
    }

    fn displays_changed(self: &Rc<Self>) {
        let shared = self.clone();
        let settle = std::env::var("GLINT_TRY_SETTLE")
            .ok()
            .and_then(|ms| ms.parse().ok())
            .map_or(SETTLE, Duration::from_millis);
        glib::timeout_add_local_once(settle, move || shared.displays.set(true));
    }

    /// Follows the size and the scale of `monitor`.
    fn follow(self: &Rc<Self>, monitor: Option<glib::Object>) {
        if let Some(monitor) = monitor {
            let shared = self.clone();
            monitor.connect_notify_local(None, move |_, _| shared.displays_changed());
        }
    }
}

/// The callbacks of one window and its page.
struct Reporter {
    page: String,
    shared: Rc<Shared>,
    context: RenderContext,
}

impl Reporter {
    fn wants_page(&self) {
        self.shared.emit(SurfaceEvent::PageWanted {
            page: self.page.clone(),
            context: Box::new(self.context.clone()),
        });
    }
}

impl WindowEvents for Reporter {
    fn dismissed(&self) {
        self.shared.emit(SurfaceEvent::Dismissed {
            page: self.page.clone(),
        });
    }
}

impl page::PageEvents for Reporter {
    fn message(&self, text: &str) {
        self.shared.emit(SurfaceEvent::Message {
            page: self.page.clone(),
            text: text.to_owned(),
        });
    }

    fn navigated(&self) {
        self.wants_page();
    }

    fn gone(&self, reason: String) {
        self.shared.emit(SurfaceEvent::RendererGone {
            page: self.page.clone(),
            reason,
        });
    }
}

/// The timer of a surface that hides by itself.
#[derive(Default)]
struct Expiry(RefCell<Option<glib::SourceId>>);

impl Expiry {
    fn stop(&self) {
        if let Some(source) = self.0.borrow_mut().take() {
            source.remove();
        }
    }

    /// Counts from now, once the surface is shown.
    fn start(self: &Rc<Self>, definition: &SurfaceDefinition, page: &str, shared: &Rc<Shared>) {
        self.stop();
        let Some(delay) = definition.behavior.auto_hide_ms else {
            return;
        };
        let (own, shared, page) = (self.clone(), shared.clone(), page.to_owned());
        let source = glib::timeout_add_local_once(Duration::from_millis(delay.into()), move || {
            own.0.borrow_mut().take();
            shared.emit(SurfaceEvent::Dismissed { page });
        });
        self.0.borrow_mut().replace(source);
    }

    /// Counts from now if it was counting: the page got something new.
    fn restart(self: &Rc<Self>, definition: &SurfaceDefinition, page: &str, shared: &Rc<Shared>) {
        if self.0.borrow().is_some() {
            self.start(definition, page, shared);
        }
    }
}

/// One surface, on every display it is shown on.
struct Surface {
    definition: SurfaceDefinition,
    layer: SurfaceLayer,
    content: Arc<SurfaceContent>,
    shown: bool,
    windows: Vec<PageWindow>,
    expiry: Rc<Expiry>,
}

struct PageWindow {
    page: String,
    place: (Display, ResolvedPlacement),
    window: gtk4::Window,
    /// Catches the click beside a layer surface.
    backdrop: Option<gtk4::Window>,
    document: Document,
}

struct Ui {
    plan: HostPlan,
    desktop: Option<x11::Desktop>,
    rules: UserContentFilter,
    shared: Rc<Shared>,
    surfaces: BTreeMap<String, Surface>,
    topology: DisplayTopology,
    stopped: bool,
    _monitors: Option<gio::ListModel>,
    _fullscreen: Option<Watch>,
}

impl Ui {
    fn new(
        plan: HostPlan,
        x11_display: Option<String>,
        events: Sender<SurfaceEvent>,
    ) -> Result<Self, BackendError> {
        gdk::set_allowed_backends(match plan.mode() {
            HostMode::X11 => "x11",
            _ => "wayland",
        });
        let unsupported = |why: String| BackendError::new(BackendErrorKind::Unsupported, why);
        gtk4::init().map_err(|error| unsupported(format!("GTK does not start: {error}")))?;
        if plan.mode() == HostMode::LayerShell && !gtk4_layer_shell::is_supported() {
            return Err(unsupported(
                "gtk4-layer-shell does not work in this session".to_owned(),
            ));
        }
        let (desktop, fullscreen) = match (plan.mode(), &x11_display) {
            (HostMode::X11, Some(display)) => (
                Some(x11::Desktop::connect(display).map_err(|error| backend_error(&error))?),
                // Without it Glint only does not hide by itself.
                watch_fullscreen(display, events.clone()).ok(),
            ),
            _ => (None, None),
        };
        window::load_style();
        let shared = Rc::new(Shared {
            events,
            displays: Cell::new(false),
            replaced: Cell::new(false),
        });
        let monitors = gdk::Display::default().map(|display| display.monitors());
        if let Some(monitors) = &monitors {
            (0..monitors.n_items()).for_each(|index| shared.follow(monitors.item(index)));
            let on_change = shared.clone();
            monitors.connect_items_changed(move |monitors, first, _, added| {
                (first..first + added).for_each(|index| on_change.follow(monitors.item(index)));
                on_change.replaced.set(true);
                on_change.displays_changed();
            });
        }
        Ok(Self {
            plan,
            desktop,
            rules: page::content_rules().map_err(failed)?,
            shared,
            surfaces: BTreeMap::new(),
            topology: window::topology(&window::displays()),
            stopped: false,
            _monitors: monitors,
            _fullscreen: fullscreen,
        })
    }

    /// Does the core's jobs between the events of the windows. A job wakes the
    /// main context, so nothing polls.
    fn run(mut self, jobs: &Receiver<Job>) {
        let context = glib::MainContext::default();
        while !self.stopped {
            context.iteration(true);
            while let Ok(job) = jobs.try_recv() {
                job(&mut self);
            }
            if self.shared.displays.take() {
                self.displays_changed();
            }
        }
        for (_, surface) in std::mem::take(&mut self.surfaces) {
            self.close(surface.windows);
        }
        // Unmaps the windows before the thread ends.
        while context.iteration(false) {}
    }

    fn window(&self, page: &str) -> Option<(&Surface, &PageWindow)> {
        self.surfaces.values().find_map(|surface| {
            let window = surface.windows.iter().find(|window| window.page == page)?;
            Some((surface, window))
        })
    }

    /// Whether another bar is in the way. Where nobody can reserve space none is,
    /// and [`show`](Self::show) says that nothing was reserved.
    fn observe_reservation(&self, edge: x11::Edge) -> Result<ReservationObservation, BackendError> {
        // A Wayland compositor puts one exclusive zone beside the other. X11
        // docks do not stack: two at one edge cover each other.
        let taken = self
            .desktop
            .as_ref()
            .map_or(Ok(false), |desktop| desktop.is_edge_taken(edge))
            .map_err(|error| backend_error(&error))?;
        Ok(if taken {
            ReservationObservation::Conflict
        } else {
            ReservationObservation::Free
        })
    }

    fn create(
        &mut self,
        definition: SurfaceDefinition,
        layer: SurfaceLayer,
        content: Arc<SurfaceContent>,
    ) -> Result<(), BackendError> {
        let id = definition.id.clone();
        if self.surfaces.contains_key(&id) {
            return Err(failed(format!("surface {id:?} is already allocated")));
        }
        let mut surface = Surface {
            definition,
            layer,
            content,
            shown: false,
            windows: Vec::new(),
            expiry: Rc::default(),
        };
        if let Err(failure) = self.fill(&mut surface) {
            self.close(surface.windows);
            return Err(failure);
        }
        self.surfaces.insert(id, surface);
        Ok(())
    }

    /// Gives `surface` a hidden window on each display it belongs to, and asks
    /// the core for their documents.
    fn fill(&self, surface: &mut Surface) -> Result<(), BackendError> {
        let displays = window::displays();
        let definition = &surface.definition;
        for place in window::places(definition, &displays)? {
            let page = if definition.placement.monitor == MonitorTarget::All {
                format!("{}@{}", definition.id, place.0.key)
            } else {
                definition.id.clone()
            };
            let origin = open_origin(&surface.content)?;
            let entry = origin
                .url(&definition.entrypoint)
                .ok_or_else(|| failed(format!("the theme has no {}", definition.entrypoint)))?;
            let reporter = Rc::new(Reporter {
                page: page.clone(),
                shared: self.shared.clone(),
                context: context(&surface.content, &place),
            });
            let document =
                Document::new(RendererPolicy::new(origin), entry, &self.rules, &reporter);
            let window = window::build(
                &self.plan,
                definition,
                surface.layer,
                &surface.content,
                &place,
                &document.view,
                &reporter,
            );
            let backdrop =
                window::on_outside_click(&self.plan, definition, &window, &place, &reporter);
            match std::env::var("GLINT_TRY_LATE")
                .ok()
                .and_then(|ms| ms.parse().ok())
            {
                Some(ms) => {
                    let reporter = reporter.clone();
                    glib::timeout_add_local_once(Duration::from_millis(ms), move || {
                        reporter.wants_page();
                    });
                }
                None => reporter.wants_page(),
            }
            surface.windows.push(PageWindow {
                page,
                place,
                window,
                backdrop,
                document,
            });
        }
        Ok(())
    }

    fn close(&self, windows: Vec<PageWindow>) {
        for one in windows {
            if let Some(backdrop) = &one.backdrop {
                backdrop.destroy();
            }
            one.window.set_child(gtk4::Widget::NONE);
            one.window.destroy();
            self.shared
                .emit(SurfaceEvent::PageClosed { page: one.page });
        }
    }

    fn show(&mut self, id: &str) -> Result<bool, BackendError> {
        let mut surface = self.surfaces.remove(id).ok_or_else(|| unknown(id))?;
        let shown = self.present(&mut surface);
        self.surfaces.insert(id.to_owned(), surface);
        shown
    }

    /// Shows the windows of `surface`. All of them, or none.
    fn present(&self, surface: &mut Surface) -> Result<bool, BackendError> {
        if surface.windows.is_empty() {
            self.fill(surface)?;
        }
        let (displays, _) = window::displays();
        let mut reserves = false;
        for one in &surface.windows {
            if let Some(backdrop) = &one.backdrop {
                backdrop.present();
            }
            let shown = window::show(
                &self.plan,
                self.desktop.as_ref(),
                &one.window,
                &surface.definition,
                surface.layer,
                &one.place.1,
                &displays,
            );
            match shown {
                Ok(reserved) => reserves |= reserved,
                Err(failure) => {
                    withdraw(surface);
                    return Err(failure);
                }
            }
        }
        surface.shown = true;
        if let Some(first) = surface.windows.first() {
            surface
                .expiry
                .start(&surface.definition, &first.page, &self.shared);
        }
        Ok(reserves)
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        let surface = self.surfaces.get_mut(id).ok_or_else(|| unknown(id))?;
        withdraw(surface);
        Ok(())
    }

    fn load(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        let (_, window) = self
            .window(page)
            .ok_or_else(|| failed(format!("there is no window {page:?}")))?;
        window.document.load(script);
        Ok(())
    }

    /// Builds every surface again for the displays there are now. A window that
    /// is moved to another display, or whose scale changes, keeps its old
    /// picture in WebKitGTK; a new one does not (SPK-003).
    fn displays_changed(&mut self) {
        let topology = window::topology(&window::displays());
        if !self.shared.replaced.take() && topology == self.topology {
            return;
        }
        self.topology = topology.clone();
        self.shared.emit(SurfaceEvent::Displays(topology));
        for id in self.surfaces.keys().cloned().collect::<Vec<_>>() {
            let Some(mut surface) = self.surfaces.remove(&id) else {
                continue;
            };
            self.close(std::mem::take(&mut surface.windows));
            let result = self.fill(&mut surface).and_then(|()| {
                if surface.shown {
                    self.present(&mut surface).map(drop)
                } else {
                    Ok(())
                }
            });
            if let Err(error) = result {
                // Tried again when the displays change the next time.
                self.close(std::mem::take(&mut surface.windows));
                self.shared.emit(SurfaceEvent::Failed {
                    page: id.clone(),
                    error,
                });
            }
            self.surfaces.insert(id, surface);
        }
    }
}

/// Hides every window of `surface`, and gives its reservation back with it.
fn withdraw(surface: &mut Surface) {
    surface.shown = false;
    surface.expiry.stop();
    for one in &surface.windows {
        one.window.set_visible(false);
        if let Some(backdrop) = &one.backdrop {
            backdrop.set_visible(false);
        }
    }
}

fn unknown(id: &str) -> BackendError {
    failed(format!("surface {id:?} is not allocated"))
}

fn open_origin(content: &SurfaceContent) -> Result<AssetOrigin, BackendError> {
    AssetOrigin::of(content).map_err(|error| failed(error.to_string()))
}

fn context(
    content: &SurfaceContent,
    (display, place): &(Display, ResolvedPlacement),
) -> RenderContext {
    let settings = gtk4::Settings::default();
    let locale = glib::language_names()
        .first()
        .and_then(|name| {
            name.split(['.', '@'])
                .next()
                .map(|name| name.replace('_', "-"))
        })
        .filter(|name| !matches!(name.as_str(), "C" | "POSIX" | ""))
        .unwrap_or_else(|| "en".to_owned());
    RenderContext {
        platform: Platform::Linux,
        scale: display.scale(),
        bounds: Bounds {
            x: place.bounds.x.round() as i32,
            y: place.bounds.y.round() as i32,
            width: place.bounds.width.round() as u32,
            height: place.bounds.height.round() as u32,
        },
        reduced_motion: settings
            .as_ref()
            .is_some_and(|settings| !settings.is_gtk_enable_animations()),
        locale,
        // GTK knows only that the user prefers dark; otherwise the theme decides.
        scheme: if settings.is_some_and(|all| all.is_gtk_application_prefer_dark_theme()) {
            ColorScheme::Dark
        } else {
            content.tokens.default_scheme()
        },
    }
}

/// Reports when another window fills the screen, and when none does any more.
fn watch_fullscreen(display: &str, events: Sender<SurfaceEvent>) -> Result<Watch, CapabilityError> {
    let desktop = x11::Desktop::connect(display)?;
    let last = Mutex::new(None);
    x11::Desktop::connect(display)?.watch(Arc::new(move || {
        let fullscreen = desktop
            .windows()
            .ok()
            .and_then(|windows| windows.into_iter().find(|one| one.active && one.fullscreen))
            .map(|window| FullscreenApp {
                app: window.app,
                workspace: window.workspace.map(|number| number.to_string()),
            });
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        if *last != fullscreen {
            last.clone_from(&fullscreen);
            let _ = events.send(SurfaceEvent::Desktop(DesktopContext {
                locked: false,
                fullscreen,
            }));
        }
    }))
}
