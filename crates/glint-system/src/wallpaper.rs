//! Wallpaper as a preference of the apply journal.
//!
//! An adapter implements [`WallpaperBackend`] for its system, display by
//! display. [`WallpaperAdapter`] makes it a [`NativeAdapter`], so the installer
//! records the previous wallpapers before it changes one, puts them back when
//! an apply fails or was interrupted, and names what it could not put back.
//!
//! Settings are [`WALLPAPER`] and [`SLIDESHOW`] for every display, or one of
//! them followed by `/` and a display. A wallpaper is the path of a picture, a
//! slideshow a [`Slideshow`] as JSON.

mod slideshow;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glint_installer::{NativeAdapter, NativeError, NativeErrorKind, RestoreSemantics};
use serde::{Deserialize, Serialize};

use slideshow::Timer;
pub use slideshow::{DailyPicture, Slideshow, SlideshowControl};

/// The setting for a still picture.
pub const WALLPAPER: &str = "wallpaper";
/// The setting for pictures that change by time.
pub const SLIDESHOW: &str = "slideshow";

/// The kinds of picture every supported system shows.
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];

/// The wallpaper of one system, per display.
pub trait WallpaperBackend: Send {
    /// The displays that can have a wallpaper of their own, by a name that
    /// stays the same while they are attached.
    ///
    /// # Errors
    ///
    /// Why they are unknown.
    fn displays(&self) -> Result<Vec<String>, NativeError>;

    /// All that [`restore`](Self::restore) needs to bring back what `display`
    /// shows now.
    ///
    /// # Errors
    ///
    /// Also when it could be read but not brought back.
    fn get(&self, display: &str) -> Result<String, NativeError>;

    /// Shows `picture` on `display`.
    ///
    /// # Errors
    ///
    /// Why the system did not take it.
    fn set(&mut self, display: &str, picture: &Path) -> Result<(), NativeError>;

    /// Brings back what [`get`](Self::get) returned.
    ///
    /// # Errors
    ///
    /// Why it is not back.
    fn restore(&mut self, display: &str, state: &str) -> Result<(), NativeError>;

    /// Seconds since local midnight, for pictures that follow the time of day.
    /// `None` when the backend has no clock.
    fn time_of_day(&self) -> Option<u32> {
        None
    }
}

/// Everything of the displays before a change.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    displays: BTreeMap<String, String>,
    /// Slideshows that ran on them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    slideshows: BTreeMap<String, Slideshow>,
}

/// A [`WallpaperBackend`] in the apply journal.
pub struct WallpaperAdapter<B: WallpaperBackend + 'static> {
    id: &'static str,
    state: Arc<Mutex<State<B>>>,
    timer: Option<Timer<B>>,
}

/// The backend and the slideshows that use it.
struct State<B> {
    backend: B,
    shows: BTreeMap<String, slideshow::Show>,
    /// What the record holds of displays without a running slideshow: not
    /// started yet, not attached now, or not brought back.
    kept: BTreeMap<String, slideshow::Saved>,
    /// Whether the record was read. Nothing writes it before.
    recalled: bool,
    /// Why it could not be read.
    unread: Option<NativeError>,
    paused: bool,
    stopped: bool,
    last_error: Option<NativeError>,
    /// Where the running slideshows are written down.
    record: Option<PathBuf>,
}

fn lock<B>(state: &Mutex<State<B>>) -> MutexGuard<'_, State<B>> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<B: WallpaperBackend + 'static> WallpaperAdapter<B> {
    /// An adapter called `id`, for example `windows.wallpaper`.
    pub fn new(id: &'static str, backend: B) -> Self {
        Self {
            id,
            state: Arc::new(Mutex::new(State {
                backend,
                shows: BTreeMap::new(),
                kept: BTreeMap::new(),
                recalled: false,
                unread: None,
                paused: false,
                stopped: false,
                last_error: None,
                record: None,
            })),
            timer: None,
        }
    }

    /// Also takes [`SLIDESHOW`]. The backend is then used from a thread of its
    /// own as well. `record` is a file for what has to survive a restart: the
    /// slideshows and the wallpapers from before them.
    ///
    /// # Errors
    ///
    /// When that thread cannot start.
    pub fn with_slideshows(mut self, record: Option<PathBuf>) -> std::io::Result<Self> {
        lock(&self.state).record = record;
        self.timer = Some(Timer::start(self.state.clone())?);
        Ok(self)
    }

    /// Pauses and stops slideshows from elsewhere. `None` without
    /// [`with_slideshows`](Self::with_slideshows).
    pub fn slideshows(&self) -> Option<SlideshowControl> {
        self.timer.as_ref().map(Timer::control)
    }

    /// The setting's kind and the displays it names.
    fn target<'a>(
        &self,
        state: &State<B>,
        setting: &'a str,
    ) -> Result<(&'a str, Vec<String>), NativeError> {
        let (kind, display) = match setting.split_once('/') {
            Some((kind, display)) => (kind, Some(display)),
            None => (setting, None),
        };
        if kind != WALLPAPER && (kind != SLIDESHOW || self.timer.is_none()) {
            return Err(NativeError::new(
                NativeErrorKind::Unsupported,
                format!("{} has no setting {setting}", self.id),
            ));
        }
        let mut displays = state.backend.displays()?;
        if let Some(display) = display {
            displays.retain(|known| known == display);
        }
        if displays.is_empty() {
            return Err(NativeError::new(
                NativeErrorKind::Unavailable,
                match display {
                    Some(display) => format!("no display {display} is attached"),
                    None => "no display is attached".to_owned(),
                },
            ));
        }
        Ok((kind, displays))
    }
}

impl<B: WallpaperBackend + 'static> NativeAdapter for WallpaperAdapter<B> {
    fn id(&self) -> &str {
        self.id
    }

    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::REVERSIBLE
    }

    fn snapshot(&mut self, setting: &str) -> Result<String, NativeError> {
        let mut state = lock(&self.state);
        state.recall()?;
        let (_, displays) = self.target(&state, setting)?;
        let mut snapshot = Snapshot {
            displays: BTreeMap::new(),
            slideshows: BTreeMap::new(),
        };
        for display in displays {
            // The picture before the slideshow, not the one it shows now.
            let before = match state.known(&display) {
                Some(known) => {
                    if let Some(slideshow) = known.slideshow {
                        snapshot.slideshows.insert(display.clone(), slideshow);
                    }
                    known.before
                }
                None => state.backend.get(&display)?,
            };
            snapshot.displays.insert(display, before);
        }
        serde_json::to_string(&snapshot).map_err(failure)
    }

    fn apply(&mut self, setting: &str, value: &str) -> Result<(), NativeError> {
        let mut state = lock(&self.state);
        state.recall()?;
        let (kind, displays) = self.target(&state, setting)?;
        if kind == WALLPAPER {
            let picture = Path::new(value);
            check_picture(picture)?;
            for display in displays {
                state.backend.set(&display, picture)?;
                state.forget(&display);
            }
            return state.save();
        }
        let slideshow = Slideshow::parse(value)?;
        for display in displays {
            state.start(&display, &slideshow)?;
        }
        drop(state);
        self.wake();
        Ok(())
    }

    fn restore(&mut self, setting: &str, snapshot: &str) -> Result<(), NativeError> {
        let _ = setting;
        let snapshot: Snapshot = serde_json::from_str(snapshot).map_err(failure)?;
        let mut state = lock(&self.state);
        // An undo goes on without it; `save` below names the problem.
        let _ = state.recall();
        let attached = state.backend.displays()?;
        let mut left = Vec::new();
        for (display, before) in &snapshot.displays {
            let wanted = slideshow::Saved {
                slideshow: snapshot
                    .slideshows
                    .get(display)
                    .filter(|_| self.timer.is_some())
                    .cloned(),
                before: before.clone(),
            };
            if let Err(error) = state.bring_back(&attached, display, wanted) {
                left.push((display, error));
            }
        }
        let saved = state.save();
        drop(state);
        self.wake();
        let Some((_, first)) = left.first() else {
            return saved;
        };
        let kind = first.kind;
        let left: Vec<String> = left
            .iter()
            .map(|(display, error)| format!("display {display}: {}", error.message))
            .collect();
        Err(NativeError::new(kind, left.join("; ")))
    }
}

impl<B: WallpaperBackend + 'static> WallpaperAdapter<B> {
    fn wake(&self) {
        if let Some(timer) = &self.timer {
            timer.wake();
        }
    }
}

fn failure(error: impl std::fmt::Display) -> NativeError {
    NativeError::new(NativeErrorKind::Failure, error.to_string())
}

/// Systems take a path that is no picture without a word and show a plain
/// colour, so it is refused here.
fn check_picture(picture: &Path) -> Result<(), NativeError> {
    let known = picture
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            PICTURES
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        });
    if picture.is_absolute() && known && picture.is_file() {
        return Ok(());
    }
    Err(NativeError::new(
        NativeErrorKind::Failure,
        format!(
            "{} is not the full path of a picture ({})",
            picture.display(),
            PICTURES.join(", ")
        ),
    ))
}
