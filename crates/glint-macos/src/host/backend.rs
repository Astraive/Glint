//! The surface backend: the core's side, and AppKit's on the main thread.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use glint_renderer::{AssetOrigin, RendererPolicy};
use glint_schema::{ColorScheme, Platform};
use glint_surfaces::{
    BackendError, BackendErrorKind, BackendSurface, Bounds, DisplayTopology, LayoutRequest,
    MonitorTarget, PlacementKind, RenderContext, ReservationObservation, ResolvedPlacement,
    SurfaceBackend, SurfaceContent, SurfaceDefinition, SurfaceEvent, SurfaceLayer,
    SurfacePlacement,
};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    NSApplicationDidChangeScreenParametersNotification, NSWorkspace,
};
use objc2_foundation::{NSArray, NSLocale, NSNotification, NSNotificationCenter};
use objc2_web_kit::WKContentRuleList;

use super::application;
use super::page::{self, Document, PageEvents};
use super::window::{self, Display, SurfacePanel, WindowEvents};

/// How long the core waits for the main thread.
const PATIENCE: Duration = Duration::from_secs(20);

thread_local! {
    /// The windows. Only the main thread has any.
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

/// A host of this process shows surfaces.
static STARTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_started() -> bool {
    STARTED.load(Ordering::SeqCst)
}

/// The surfaces of a macOS login session: AppKit panels with WKWebView pages, on
/// the main thread that [`with_application`](super::with_application) keeps for
/// them. This is the core's side, for any thread.
#[derive(Debug)]
pub struct MacosSurfaces {
    events: Receiver<SurfaceEvent>,
}

fn failed(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorKind::Failure, message)
}

fn unknown(id: &str) -> BackendError {
    failed(format!("surface {id:?} is not allocated"))
}

/// Waits for what the main thread sends.
fn wait<T>(answer: &Receiver<Result<T, BackendError>>) -> Result<T, BackendError> {
    answer.recv_timeout(PATIENCE).unwrap_or_else(|error| {
        Err(match error {
            RecvTimeoutError::Timeout => {
                BackendError::new(BackendErrorKind::Timeout, "AppKit does not answer")
            }
            RecvTimeoutError::Disconnected => {
                BackendError::new(BackendErrorKind::Unavailable, "AppKit has ended")
            }
        })
    })
}

/// Has the main thread do `job`, which nobody waits for.
fn send(job: impl FnOnce(&mut Ui) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        UI.with_borrow_mut(|ui| ui.as_mut().map(job));
    });
}

/// Has the main thread do `job` and waits for it.
fn ask<T: Send + 'static>(
    job: impl FnOnce(&mut Ui) -> Result<T, BackendError> + Send + 'static,
) -> Result<T, BackendError> {
    let (reply, answer) = mpsc::channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let late = given_up.clone();
    send(move |ui| {
        // Nobody waits any more, and nobody would know of the result.
        if !late.load(Ordering::SeqCst) {
            let _ = reply.send(job(ui));
        }
    });
    let result = wait(&answer);
    given_up.store(true, Ordering::SeqCst);
    result
}

impl MacosSurfaces {
    /// Prepares the main thread. Opens no window.
    ///
    /// # Errors
    ///
    /// `unsupported` outside [`with_application`](super::with_application), so
    /// also outside a login session; `failure` when WebKit does not start.
    pub fn start() -> Result<Self, BackendError> {
        if !application::is_running() {
            return Err(BackendError::new(
                BackendErrorKind::Unsupported,
                "only a login session has a desktop for windows",
            ));
        }
        let (events, received) = mpsc::channel();
        let (started, answer) = mpsc::channel();
        DispatchQueue::main().exec_async(move || {
            let main_thread = MainThreadMarker::new().expect("the main queue's thread");
            page::content_rules(main_thread, move |rules| {
                let ui = rules.map(|rules| Ui::new(main_thread, rules, events.clone()));
                let _ = started.send(ui.map(|ui| UI.set(Some(ui))).map_err(failed));
            });
        });
        wait(&answer)?;
        STARTED.store(true, Ordering::SeqCst);
        Ok(Self { events: received })
    }
}

impl Drop for MacosSurfaces {
    fn drop(&mut self) {
        STARTED.store(false, Ordering::SeqCst);
        // Waits, so that no window outlives it.
        let _ = ask(|ui| {
            for (_, surface) in std::mem::take(&mut ui.surfaces) {
                ui.close(surface.windows);
            }
            Ok(())
        });
        DispatchQueue::main().exec_async(|| UI.set(None));
    }
}

impl SurfaceBackend for MacosSurfaces {
    fn name(&self) -> &str {
        "macos"
    }

    fn supports_placement(&self, _kind: PlacementKind) -> bool {
        true
    }

    fn marks_surfaces(&self) -> bool {
        true
    }

    /// Nobody can reserve screen space on macOS, so nobody is in the way either.
    /// [`show`](Self::show) says that nothing was reserved: a panel is an overlay.
    fn observe_reservation(
        &self,
        _definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        Ok(ReservationObservation::Free)
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&Arc<SurfaceContent>>,
    ) -> Result<(), BackendError> {
        let content = content
            .cloned()
            .ok_or_else(|| failed("nobody said which package its page is in"))?;
        if let Some(reason) = self.bundled_only()
            && !content.is_bundled()
        {
            return Err(BackendError::new(BackendErrorKind::Unsupported, reason));
        }
        let definition = definition.clone();
        ask(move |ui| ui.create(definition, layer, content))
    }

    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError> {
        let id = id.to_owned();
        ask(move |ui| ui.show(&id))?;
        Ok(BackendSurface::new(false))
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        let id = id.to_owned();
        ask(move |ui| {
            let surface = ui.surfaces.get_mut(&id).ok_or_else(|| unknown(&id))?;
            surface.shown = None;
            surface.windows.iter().for_each(|one| one.window.withdraw());
            Ok(())
        })
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        let id = id.to_owned();
        ask(move |ui| {
            let surface = ui.surfaces.remove(&id).ok_or_else(|| unknown(&id))?;
            ui.close(surface.windows);
            Ok(())
        })
    }

    /// Always: `docs/security/webview-runtimes.md` names no macOS version yet
    /// whose WebKit is new enough for other people's code.
    fn bundled_only(&self) -> Option<String> {
        Some(
            "it is not known yet which macOS version is safe enough for other people's themes, \
             so only the default theme is shown"
                .to_owned(),
        )
    }

    fn events(&mut self) -> Vec<SurfaceEvent> {
        self.events.try_iter().collect()
    }

    fn load(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        let (page, script) = (page.to_owned(), script.to_owned());
        ask(move |ui| {
            let (_, window) = ui
                .find(&page)
                .ok_or_else(|| failed(format!("there is no window {page:?}")))?;
            window.document.load(&script);
            Ok(())
        })
    }

    fn post(&mut self, page: &str, text: String) {
        let page = page.to_owned();
        send(move |ui| {
            if let Some((id, window)) = ui.find(&page) {
                window.document.deliver(&text);
                let id = id.to_owned();
                // The page got something new, so its time starts again.
                ui.count_down(&id);
            }
        });
    }
}

/// The callbacks of one window and its page.
struct Reporter {
    page: String,
    events: Sender<SurfaceEvent>,
    context: RenderContext,
}

impl Reporter {
    fn emit(&self, event: SurfaceEvent) {
        // The core may be gone already.
        let _ = self.events.send(event);
    }

    fn wants_page(&self) {
        self.emit(SurfaceEvent::PageWanted {
            page: self.page.clone(),
            context: Box::new(self.context.clone()),
        });
    }
}

impl WindowEvents for Reporter {
    fn dismissed(&self) {
        self.emit(SurfaceEvent::Dismissed {
            page: self.page.clone(),
        });
    }
}

impl PageEvents for Reporter {
    fn message(&self, text: &str) {
        self.emit(SurfaceEvent::Message {
            page: self.page.clone(),
            text: text.to_owned(),
        });
    }

    fn navigated(&self) {
        self.wants_page();
    }

    fn gone(&self, reason: String) {
        self.emit(SurfaceEvent::RendererGone {
            page: self.page.clone(),
            reason,
        });
    }
}

/// One surface, on every display it is shown on.
struct Surface {
    definition: SurfaceDefinition,
    layer: SurfaceLayer,
    content: Arc<SurfaceContent>,
    /// Set while it is shown: the number of the countdown that hides it.
    shown: Option<u64>,
    windows: Vec<PageWindow>,
}

struct PageWindow {
    page: String,
    window: Retained<SurfacePanel>,
    document: Document,
}

struct Ui {
    main_thread: MainThreadMarker,
    rules: Retained<WKContentRuleList>,
    events: Sender<SurfaceEvent>,
    surfaces: BTreeMap<String, Surface>,
    topology: DisplayTopology,
    countdowns: Cell<u64>,
}

impl Ui {
    fn new(
        main_thread: MainThreadMarker,
        rules: Retained<WKContentRuleList>,
        events: Sender<SurfaceEvent>,
    ) -> Self {
        let changed = RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
            send(Ui::displays_changed);
        });
        // SAFETY: a notification of AppKit, and a block that takes one. Glint
        // observes it for the life of the process; without a host the block does
        // nothing.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                None,
                &changed,
            );
        }
        Self {
            main_thread,
            rules,
            events,
            surfaces: BTreeMap::new(),
            topology: window::topology(&window::displays(main_thread)),
            countdowns: Cell::new(0),
        }
    }

    fn emit(&self, event: SurfaceEvent) {
        let _ = self.events.send(event);
    }

    fn find(&self, page: &str) -> Option<(&str, &PageWindow)> {
        self.surfaces.iter().find_map(|(id, surface)| {
            let window = surface.windows.iter().find(|window| window.page == page)?;
            Some((id.as_str(), window))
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
            shown: None,
            windows: Vec::new(),
        };
        if let Err(error) = self.fill(&mut surface) {
            self.close(surface.windows);
            return Err(error);
        }
        self.surfaces.insert(id, surface);
        Ok(())
    }

    /// Gives `surface` a hidden window on each display it belongs to, and asks
    /// the core for their documents.
    fn fill(&self, surface: &mut Surface) -> Result<(), BackendError> {
        let displays = window::displays(self.main_thread);
        let definition = &surface.definition;
        let request = LayoutRequest::new(&definition.placement);
        let places = SurfacePlacement::resolve(&window::topology(&displays), &request)
            .map_err(|error| BackendError::new(error.kind(), error.to_string()))?;
        for place in places {
            let Some(display) = displays.iter().find(|one| one.key == place.display_id) else {
                continue;
            };
            let page = if definition.placement.monitor == MonitorTarget::All {
                format!("{}@{}", definition.id, display.key)
            } else {
                definition.id.clone()
            };
            let origin =
                AssetOrigin::of(&surface.content).map_err(|error| failed(error.to_string()))?;
            let entry = origin
                .url(&definition.entrypoint)
                .ok_or_else(|| failed(format!("the theme has no {}", definition.entrypoint)))?;
            let reporter = Rc::new(Reporter {
                page: page.clone(),
                events: self.events.clone(),
                context: context(self.main_thread, &surface.content, display, &place),
            });
            let document = Document::new(
                self.main_thread,
                RendererPolicy::new(origin),
                entry,
                &self.rules,
                reporter.clone(),
            );
            let window = SurfacePanel::new(
                self.main_thread,
                definition,
                surface.layer,
                &surface.content,
                (display, place.bounds),
                &document.view,
                reporter.clone(),
            );
            reporter.wants_page();
            surface.windows.push(PageWindow {
                page,
                window,
                document,
            });
        }
        Ok(())
    }

    fn close(&self, windows: Vec<PageWindow>) {
        for one in windows {
            one.window.withdraw();
            one.document.close();
            one.window.close();
            self.emit(SurfaceEvent::PageClosed { page: one.page });
        }
    }

    fn show(&mut self, id: &str) -> Result<(), BackendError> {
        let surface = self.surfaces.get_mut(id).ok_or_else(|| unknown(id))?;
        for one in &surface.windows {
            one.window.present(surface.definition.behavior.focus);
        }
        surface.shown = Some(0);
        self.count_down(id);
        Ok(())
    }

    /// Has a shown surface that hides by itself do so after its time from now.
    fn count_down(&mut self, id: &str) {
        let Some(surface) = self.surfaces.get_mut(id) else {
            return;
        };
        let (Some(delay), Some(_)) = (surface.definition.behavior.auto_hide_ms, surface.shown)
        else {
            return;
        };
        let number = self.countdowns.get() + 1;
        self.countdowns.set(number);
        surface.shown = Some(number);
        let id = id.to_owned();
        let after = Duration::from_millis(delay.into());
        let when = DispatchTime::try_from(after).unwrap_or(DispatchTime::NOW);
        let _ = DispatchQueue::main().after(when, move || {
            UI.with_borrow(|ui| {
                let Some(ui) = ui else { return };
                let due = ui.surfaces.get(&id);
                if let Some(due) = due.filter(|surface| surface.shown == Some(number))
                    && let Some(first) = due.windows.first()
                {
                    ui.emit(SurfaceEvent::Dismissed {
                        page: first.page.clone(),
                    });
                }
            });
        });
    }

    /// Builds every surface again for the displays there are now.
    fn displays_changed(&mut self) {
        let topology = window::topology(&window::displays(self.main_thread));
        if topology == self.topology {
            return;
        }
        self.topology = topology.clone();
        self.emit(SurfaceEvent::Displays(topology));
        for id in self.surfaces.keys().cloned().collect::<Vec<_>>() {
            let Some(mut surface) = self.surfaces.remove(&id) else {
                continue;
            };
            self.close(std::mem::take(&mut surface.windows));
            let filled = self.fill(&mut surface);
            let shown = surface.shown.is_some();
            if let Err(error) = filled {
                // Tried again when the displays change the next time.
                self.close(std::mem::take(&mut surface.windows));
                self.emit(SurfaceEvent::Failed {
                    page: id.clone(),
                    error,
                });
            }
            self.surfaces.insert(id.clone(), surface);
            if shown {
                let _ = self.show(&id);
            }
        }
    }
}

fn context(
    main_thread: MainThreadMarker,
    content: &SurfaceContent,
    display: &Display,
    place: &ResolvedPlacement,
) -> RenderContext {
    // SAFETY: constant strings of AppKit.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let scheme = NSApplication::sharedApplication(main_thread)
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]))
        .map(|best| {
            if &*best == dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            }
        });
    let locale = NSLocale::preferredLanguages()
        .firstObject()
        .map_or_else(|| "en".to_owned(), |language| language.to_string());
    RenderContext {
        platform: Platform::Macos,
        scale: display.scale(),
        bounds: Bounds {
            x: place.bounds.x.round() as i32,
            y: place.bounds.y.round() as i32,
            width: place.bounds.width.round() as u32,
            height: place.bounds.height.round() as u32,
        },
        reduced_motion: NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion(),
        locale,
        scheme: scheme.unwrap_or_else(|| content.tokens.default_scheme()),
    }
}
