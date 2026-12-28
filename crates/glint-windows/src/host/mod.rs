//! The Windows surface host (WIN-003, WIN-004, WIN-005, WIN-008).
//!
//! [`WindowsHost`] is the shell's [`SurfaceBackend`]. Its windows live on a thread
//! of their own with a message loop. The core sends work there and waits for the
//! answer; the thread never waits for the core, but reports what happens through
//! [`SurfaceBackend::events`]. So neither a busy core nor a hung page can freeze
//! the other side.

mod appbar;
mod monitors;
mod page;
mod paint;
mod ui;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use glint_renderer::Engine;
use glint_surfaces::{
    BackendError, BackendErrorKind, BackendSurface, PlacementKind, ReservationObservation,
    SurfaceBackend, SurfaceContent, SurfaceDefinition, SurfaceEvent, SurfaceLayer,
};

pub(crate) use appbar::release_all;
pub(crate) use page::runtime_version;
use ui::{Report, Ui, Work};

/// Longer than any answer took. Creating a view is not part of one.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// Glint's windows on this desktop. Dropping it closes them.
#[derive(Debug)]
pub struct WindowsHost {
    hub: isize,
    work: Sender<Work>,
    events: Receiver<Report>,
    thread: Option<JoinHandle<()>>,
    bundled_only: Option<String>,
}

fn gone() -> BackendError {
    BackendError::new(
        BackendErrorKind::Unavailable,
        "the thread with Glint's windows has ended",
    )
}

impl WindowsHost {
    /// Starts the window thread. No window is visible yet and WebView2 does not
    /// run. `data` is the directory where the engine keeps its files.
    ///
    /// # Errors
    ///
    /// `unavailable` without the WebView2 Runtime, with how to install it, or
    /// `failure` when this session has no windows.
    pub fn start(data: &Path) -> Result<Self, BackendError> {
        let version = runtime_version()?;
        let bundled_only = Engine::WebView2
            .check(&version)
            .err()
            .map(|outdated| outdated.to_string());
        let (sender, work) = mpsc::channel();
        let (happened, events) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let data = data.to_owned();
        let thread = thread::Builder::new()
            .name("glint-windows".to_owned())
            .spawn(move || ui::run(data, work, happened, &ready))
            .map_err(|error| BackendError::new(BackendErrorKind::Failure, error.to_string()))?;
        let hub = started.recv().map_err(|_| gone())??;
        Ok(Self {
            hub,
            work: sender,
            events,
            thread: Some(thread),
            bundled_only,
        })
    }

    /// Has the window thread run `work` and waits for its answer.
    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Rc<Ui>) -> Result<T, BackendError> + Send + 'static,
    ) -> Result<T, BackendError> {
        let (sender, answer) = mpsc::channel();
        let given_up = Arc::new(AtomicBool::new(false));
        let late = given_up.clone();
        self.send(Box::new(move |ui| {
            // Nobody waits any more, and nobody would know of the result.
            if !late.load(Ordering::SeqCst) {
                let _ = sender.send(work(ui));
            }
        }))?;
        answer
            .recv_timeout(ANSWER_LIMIT)
            .unwrap_or_else(|error| match error {
                RecvTimeoutError::Timeout => {
                    given_up.store(true, Ordering::SeqCst);
                    Err(BackendError::new(
                        BackendErrorKind::Timeout,
                        "the thread with Glint's windows does not answer",
                    ))
                }
                RecvTimeoutError::Disconnected => Err(gone()),
            })
    }

    fn send(&self, work: Work) -> Result<(), BackendError> {
        self.work.send(work).map_err(|_| gone())?;
        ui::wake(self.hub);
        Ok(())
    }
}

impl Drop for WindowsHost {
    fn drop(&mut self) {
        let closed = self.ask(|ui| {
            ui.close();
            Ok(())
        });
        if let Some(thread) = self.thread.take()
            && closed.is_ok()
        {
            let _ = thread.join();
        }
    }
}

impl SurfaceBackend for WindowsHost {
    fn name(&self) -> &str {
        "windows"
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        // Windows documents no way to put a window between the wallpaper and the
        // desktop's icons.
        kind != PlacementKind::Desktop
    }

    fn marks_surfaces(&self) -> bool {
        true
    }

    /// Explorer never refuses an edge: it puts a bar beside its taskbar and the
    /// bars that are there.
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
        self.check_placement(definition.placement.kind)?;
        let content = content.cloned().ok_or_else(|| {
            BackendError::new(
                BackendErrorKind::Failure,
                "nobody said which package its page is in",
            )
        })?;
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
        self.ask(move |ui| ui.destroy(&id))
    }

    fn events(&mut self) -> Vec<SurfaceEvent> {
        self.events.try_iter().map(|(event, _)| event).collect()
    }

    fn load(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        let (page, script) = (page.to_owned(), script.to_owned());
        self.ask(move |ui| ui.load(&page, script))
    }

    fn post(&mut self, page: &str, text: String) {
        let page = page.to_owned();
        // A page that is slow must not hold up the core.
        let _ = self.send(Box::new(move |ui| ui.post(&page, &text)));
    }

    fn bundled_only(&self) -> Option<String> {
        self.bundled_only.clone()
    }
}
