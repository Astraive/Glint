//! Pictures that change by time (WIN-014). One thread sleeps until the next
//! change is due; it does not poll.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use glint_installer::{NativeError, NativeErrorKind};
use serde::{Deserialize, Serialize};

use super::{State, WallpaperBackend, check_picture, failure, lock};

/// Shorter intervals would keep the desktop busy.
const SHORTEST: u64 = 10;
const DAY: u32 = 24 * 60 * 60;
/// The clock can be set, or the computer can sleep, so a picture that follows
/// the time of day is compared with the clock at least this often.
const LONGEST_SLEEP: Duration = Duration::from_secs(60 * 60);

/// Which picture to show when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, untagged)]
pub enum Slideshow {
    /// The next picture after a fixed time, over and over.
    #[serde(rename_all = "camelCase")]
    Every {
        /// Seconds between two pictures.
        every_seconds: u64,
        /// The pictures, in order.
        pictures: Vec<PathBuf>,
    },
    /// A picture from a time of day until the next one's.
    Daily {
        /// The pictures, in any order.
        daily: Vec<DailyPicture>,
    },
}

/// A picture that starts at a time of day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DailyPicture {
    /// Local time, `HH:MM`.
    pub from: String,
    /// The picture.
    pub picture: PathBuf,
}

impl DailyPicture {
    fn second(&self) -> Option<u32> {
        let (hour, minute) = self.from.split_once(':')?;
        if hour.len() != 2 || minute.len() != 2 {
            return None;
        }
        let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
        (hour < 24 && minute < 60).then_some((hour * 60 + minute) * 60)
    }
}

impl Slideshow {
    pub(super) fn parse(value: &str) -> Result<Self, NativeError> {
        let refuse = |why: &str| {
            Err(NativeError::new(
                NativeErrorKind::Failure,
                format!("not a slideshow: {why}"),
            ))
        };
        let mut show: Self = match serde_json::from_str(value) {
            Ok(show) => show,
            Err(error) => return refuse(&error.to_string()),
        };
        match &mut show {
            Self::Every {
                every_seconds,
                pictures,
            } => {
                if *every_seconds < SHORTEST {
                    return refuse(&format!("a picture stays at least {SHORTEST} seconds"));
                }
                if pictures.len() < 2 {
                    return refuse("it needs two pictures");
                }
            }
            Self::Daily { daily } => {
                if daily.is_empty() {
                    return refuse("it has no picture");
                }
                if daily.iter().any(|entry| entry.second().is_none()) {
                    return refuse("a time is written HH:MM");
                }
                daily.sort_by_key(DailyPicture::second);
            }
        }
        for picture in show.pictures() {
            check_picture(picture)?;
        }
        Ok(show)
    }

    fn pictures(&self) -> Vec<&PathBuf> {
        match self {
            Self::Every { pictures, .. } => pictures.iter().collect(),
            Self::Daily { daily } => daily.iter().map(|entry| &entry.picture).collect(),
        }
    }

    /// The picture for now and how long it stays. `after` is the one shown
    /// before, which only a fixed interval looks at.
    fn next(&self, after: Option<usize>, time_of_day: Option<u32>) -> Option<(usize, Duration)> {
        match self {
            Self::Every {
                every_seconds,
                pictures,
            } => Some((
                after.map_or(0, |index| (index + 1) % pictures.len()),
                Duration::from_secs(*every_seconds),
            )),
            Self::Daily { daily } => {
                let now = time_of_day?;
                let next = daily
                    .iter()
                    .position(|entry| entry.second().is_some_and(|start| start > now));
                // Before the first one, yesterday's last one still holds.
                let current = next.unwrap_or(daily.len()).checked_sub(1);
                let start = match next {
                    Some(index) => daily[index].second()?,
                    None => daily[0].second()? + DAY,
                };
                let sleep = Duration::from_secs(u64::from(start - now));
                Some((current.unwrap_or(daily.len() - 1), sleep.min(LONGEST_SLEEP)))
            }
        }
    }
}

/// What survives a restart of Glint, per display.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    /// Goes on when it can. Without one the slideshow is over, and only the
    /// wallpaper from before is still due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) slideshow: Option<Slideshow>,
    /// What the display showed before.
    pub(super) before: String,
}

/// A slideshow on one display.
pub(super) struct Show {
    slideshow: Slideshow,
    /// What the display showed before.
    before: String,
    shown: usize,
    due: Instant,
}

impl Show {
    fn saved(&self) -> Saved {
        Saved {
            slideshow: Some(self.slideshow.clone()),
            before: self.before.clone(),
        }
    }
}

impl<B: WallpaperBackend> State<B> {
    /// The slideshow of `display` and the wallpaper from before it.
    pub(super) fn known(&self, display: &str) -> Option<Saved> {
        let running = self.shows.get(display).map(Show::saved);
        running.or_else(|| self.kept.get(display).cloned())
    }

    /// Nothing is due on `display` any more.
    pub(super) fn forget(&mut self, display: &str) {
        self.shows.remove(display);
        self.kept.remove(display);
    }

    /// Starts `slideshow` on `display`, in place of the one that runs there.
    pub(super) fn start(
        &mut self,
        display: &str,
        slideshow: &Slideshow,
    ) -> Result<(), NativeError> {
        let before = match self.known(display) {
            Some(known) => known.before,
            None => self.backend.get(display)?,
        };
        self.start_over(display, slideshow, before)?;
        self.save()
    }

    fn start_over(
        &mut self,
        display: &str,
        slideshow: &Slideshow,
        before: String,
    ) -> Result<(), NativeError> {
        let Some((shown, stay)) = slideshow.next(None, self.backend.time_of_day()) else {
            return Err(NativeError::new(
                NativeErrorKind::Unsupported,
                "there is no local time here, so pictures cannot follow it",
            ));
        };
        self.backend.set(display, slideshow.pictures()[shown])?;
        self.kept.remove(display);
        self.shows.insert(
            display.to_owned(),
            Show {
                slideshow: slideshow.clone(),
                before,
                shown,
                due: Instant::now() + stay,
            },
        );
        Ok(())
    }

    /// Makes `display` what `wanted` says. What fails is kept for the next
    /// start if a slideshow has changed this display; otherwise only the
    /// caller knows its wallpaper from before.
    pub(super) fn bring_back(
        &mut self,
        attached: &[String],
        display: &str,
        wanted: Saved,
    ) -> Result<(), NativeError> {
        let changed = wanted.slideshow.is_some() || self.known(display).is_some();
        self.forget(display);
        let result = if attached.iter().any(|known| known == display) {
            self.backend
                .restore(display, &wanted.before)
                .and_then(|()| match &wanted.slideshow {
                    Some(slideshow) => self.start_over(display, slideshow, wanted.before.clone()),
                    None => Ok(()),
                })
        } else {
            Err(NativeError::new(
                NativeErrorKind::Unavailable,
                "it is not attached",
            ))
        };
        if result.is_err() && changed {
            self.kept.insert(display.to_owned(), wanted);
        }
        result
    }

    /// Reads what an earlier process recorded, once and before anything is
    /// written there. A record that cannot be read is put aside and named by
    /// [`load`](Self::load).
    ///
    /// # Errors
    ///
    /// When it cannot be put aside either, for example while another program
    /// holds it. It may be the only copy of a wallpaper from before, so nothing
    /// is changed or written until it can.
    pub(super) fn recall(&mut self) -> Result<(), NativeError> {
        if self.recalled {
            return Ok(());
        }
        if let Some(record) = &self.record {
            let read = match fs::read_to_string(record) {
                Ok(text) => serde_json::from_str(&text).map_err(failure),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
                Err(error) => Err(failure(error)),
            };
            match read {
                Ok(mut kept) => {
                    // What an undo kept meanwhile is newer.
                    kept.append(&mut self.kept);
                    self.kept = kept;
                }
                Err(error) => {
                    fs::rename(record, record.with_extension("unreadable")).map_err(|_| {
                        failure(format!(
                            "{} can be neither read nor put aside: {}",
                            record.display(),
                            error.message
                        ))
                    })?;
                    self.unread = Some(error);
                }
            }
        }
        self.recalled = true;
        Ok(())
    }

    /// Records what runs and what is kept, so that no wallpaper from before is
    /// lost when Glint stops.
    pub(super) fn save(&mut self) -> Result<(), NativeError> {
        self.recall()?;
        let Some(record) = &self.record else {
            return Ok(());
        };
        let mut saved = self.kept.clone();
        let running = self.shows.iter();
        saved.extend(running.map(|(display, show)| (display.clone(), show.saved())));
        write(record, &serde_json::to_string(&saved).map_err(failure)?)
            .map_err(|error| failure(format!("the slideshow could not be recorded: {error}")))
    }

    /// Goes on with everything that is kept.
    fn load(&mut self) -> Result<(), NativeError> {
        self.recall()?;
        let mut left: Vec<String> = Vec::new();
        left.extend(self.unread.take().map(|error| error.message));
        if !self.kept.is_empty() {
            let attached = self.backend.displays()?;
            for (display, wanted) in self.kept.clone() {
                let result = match &wanted.slideshow {
                    Some(slideshow) if attached.contains(&display) => {
                        self.start_over(&display, slideshow, wanted.before)
                    }
                    _ => self.bring_back(&attached, &display, wanted),
                };
                if let Err(error) = result {
                    left.push(format!("display {display}: {}", error.message));
                }
            }
            left.extend(self.save().err().map(|error| error.message));
        }
        all_done(&left)
    }

    /// Ends every slideshow. A wallpaper that cannot come back now stays due.
    fn stop(&mut self) -> Result<(), NativeError> {
        self.recall()?;
        let mut ended = self.kept.clone();
        let running = self.shows.iter();
        ended.extend(running.map(|(display, show)| (display.clone(), show.saved())));
        if ended.is_empty() {
            return Ok(());
        }
        let attached = self.backend.displays()?;
        let mut left = Vec::new();
        for (display, known) in ended {
            let wanted = Saved {
                slideshow: None,
                before: known.before,
            };
            if let Err(error) = self.bring_back(&attached, &display, wanted) {
                left.push(format!("display {display}: {}", error.message));
            }
        }
        left.extend(self.save().err().map(|error| error.message));
        all_done(&left)
    }

    /// Shows what is due by `now` and returns when to look again.
    fn advance(&mut self, now: Instant) -> Option<Instant> {
        if self.paused {
            return None;
        }
        let time_of_day = self.backend.time_of_day();
        for (display, show) in &mut self.shows {
            if show.due > now {
                continue;
            }
            let pictures = show.slideshow.pictures();
            let Some((picture, stay)) = show.slideshow.next(Some(show.shown), time_of_day) else {
                show.due = now + LONGEST_SLEEP;
                continue;
            };
            // A picture that was deleted meanwhile is left out; the display
            // keeps the last one that worked.
            if picture != show.shown {
                let result = check_picture(pictures[picture])
                    .and_then(|()| self.backend.set(display, pictures[picture]));
                if let Err(error) = result {
                    self.last_error = Some(error);
                }
            }
            show.shown = picture;
            show.due = now + stay;
        }
        self.shows.values().map(|show| show.due).min()
    }
}

fn write(record: &Path, text: &str) -> std::io::Result<()> {
    let new = record.with_extension("new");
    let mut file = fs::File::create(&new)?;
    file.write_all(text.as_bytes())?;
    // Before the old one is replaced: a power cut must not leave an empty one.
    file.sync_all()?;
    drop(file);
    fs::rename(&new, record)
}

/// An error that names what is `left`, if anything.
fn all_done(left: &[String]) -> Result<(), NativeError> {
    if left.is_empty() {
        Ok(())
    } else {
        Err(failure(left.join("; ")))
    }
}

/// The thread that changes pictures.
pub(super) struct Timer<B: WallpaperBackend + 'static> {
    state: Arc<Mutex<State<B>>>,
    changed: Arc<Condvar>,
    worker: Option<JoinHandle<()>>,
}

impl<B: WallpaperBackend + 'static> Timer<B> {
    pub(super) fn start(state: Arc<Mutex<State<B>>>) -> std::io::Result<Self> {
        let changed = Arc::new(Condvar::new());
        let worker = {
            let (state, changed) = (state.clone(), changed.clone());
            thread::Builder::new()
                .name("glint-slideshow".to_owned())
                .spawn(move || {
                    let mut state = lock(&state);
                    while !state.stopped {
                        let now = Instant::now();
                        state = match state.advance(now) {
                            Some(due) => changed
                                .wait_timeout(state, due.saturating_duration_since(now))
                                .map_or_else(|broken| broken.into_inner().0, |(state, _)| state),
                            None => changed
                                .wait(state)
                                .unwrap_or_else(std::sync::PoisonError::into_inner),
                        };
                    }
                })?
        };
        Ok(Self {
            state,
            changed,
            worker: Some(worker),
        })
    }

    pub(super) fn wake(&self) {
        self.changed.notify_all();
    }

    pub(super) fn control(&self) -> SlideshowControl {
        SlideshowControl {
            shared: Arc::new((self.state.clone(), self.changed.clone())),
        }
    }
}

impl<B: WallpaperBackend + 'static> Drop for Timer<B> {
    fn drop(&mut self) {
        lock(&self.state).stopped = true;
        self.wake();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

trait Control: Send + Sync {
    fn load(&self) -> Result<(), NativeError>;
    fn pause(&self, paused: bool);
    fn stop(&self) -> Result<(), NativeError>;
    fn last_error(&self) -> Option<NativeError>;
}

impl<B: WallpaperBackend + 'static> Control for (Arc<Mutex<State<B>>>, Arc<Condvar>) {
    fn load(&self) -> Result<(), NativeError> {
        let result = lock(&self.0).load();
        self.1.notify_all();
        result
    }

    fn pause(&self, paused: bool) {
        lock(&self.0).paused = paused;
        self.1.notify_all();
    }

    fn stop(&self) -> Result<(), NativeError> {
        let result = lock(&self.0).stop();
        self.1.notify_all();
        result
    }

    fn last_error(&self) -> Option<NativeError> {
        lock(&self.0).last_error.clone()
    }
}

/// Pauses and stops the slideshows of one adapter, from any thread.
#[derive(Clone)]
pub struct SlideshowControl {
    shared: Arc<dyn Control>,
}

impl SlideshowControl {
    /// Carries on with the slideshows that ran when Glint last stopped, and
    /// brings back the wallpapers that could not come back then. Call it once
    /// this process is the only Glint of the user.
    ///
    /// # Errors
    ///
    /// Names the displays where that failed. The others go on, and those stay
    /// recorded for the next time.
    pub fn continue_saved(&self) -> Result<(), NativeError> {
        self.shared.load()
    }

    /// The pictures stay as they are until [`resume`](Self::resume), for as
    /// long as Glint is switched off.
    pub fn pause(&self) {
        self.shared.pause(true);
    }

    /// Carries on. A picture that was due meanwhile comes at once.
    pub fn resume(&self) {
        self.shared.pause(false);
    }

    /// Ends every slideshow and brings back the wallpapers from before.
    ///
    /// # Errors
    ///
    /// Names the displays that kept a picture of the slideshow. Their wallpapers
    /// from before stay recorded for [`continue_saved`](Self::continue_saved).
    pub fn stop(&self) -> Result<(), NativeError> {
        self.shared.stop()
    }

    /// The last picture that could not be shown on time.
    pub fn last_error(&self) -> Option<NativeError> {
        self.shared.last_error()
    }
}
