//! LNX-005, WIN-002, WIN-014, MAC-003: the wallpaper adapter over a synthetic
//! desktop. Each adapter crate tests its own backend.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glint_installer::{NativeAdapter, NativeError, NativeErrorKind};
use glint_system::wallpaper::{SLIDESHOW, WALLPAPER, WallpaperAdapter, WallpaperBackend};
use serde_json::json;

#[derive(Default)]
struct Desk {
    shown: BTreeMap<String, String>,
    refuses: Option<String>,
    seconds: u32,
}

#[derive(Clone, Default)]
struct Desktop(Arc<Mutex<Desk>>);

impl Desktop {
    fn with_two_displays() -> Self {
        let desktop = Self::default();
        for display in ["left", "right"] {
            let old = format!("old-{display}");
            let mut desk = desktop.0.lock().unwrap();
            desk.shown.insert(display.to_owned(), old);
        }
        desktop
    }
    fn shows(&self, display: &str) -> String {
        let shown = self.0.lock().unwrap().shown[display].clone();
        Path::new(&shown)
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }
    fn waits_for(&self, display: &str, picture: &str) {
        let start = Instant::now();
        while self.shows(display) != picture {
            assert!(start.elapsed() < Duration::from_secs(30), "no {picture}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl WallpaperBackend for Desktop {
    fn displays(&self) -> Result<Vec<String>, NativeError> {
        Ok(self.0.lock().unwrap().shown.keys().cloned().collect())
    }
    fn get(&self, display: &str) -> Result<String, NativeError> {
        Ok(self.0.lock().unwrap().shown[display].clone())
    }
    fn set(&mut self, display: &str, picture: &Path) -> Result<(), NativeError> {
        self.restore(display, picture.to_str().unwrap())
    }
    fn restore(&mut self, display: &str, state: &str) -> Result<(), NativeError> {
        let mut desk = self.0.lock().unwrap();
        if desk.refuses.as_deref() == Some(display) {
            return Err(NativeError::new(
                NativeErrorKind::PermissionDenied,
                "refused",
            ));
        }
        desk.shown.insert(display.to_owned(), state.to_owned());
        Ok(())
    }
    fn time_of_day(&self) -> Option<u32> {
        Some(self.0.lock().unwrap().seconds)
    }
}

fn pictures(dir: &Path) -> Vec<PathBuf> {
    ["one", "two", "three"]
        .iter()
        .map(|name| {
            let path = dir.join(format!("{name}.png"));
            fs::write(&path, "synthetic").unwrap();
            path
        })
        .collect()
}

#[test]
fn each_display_gets_its_own_wallpaper_back() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone());
    assert!(adapter.semantics().is_reversible());

    let before = adapter.snapshot(WALLPAPER).unwrap();
    adapter
        .apply(WALLPAPER, pictures[0].to_str().unwrap())
        .unwrap();
    assert_eq!(
        (desktop.shows("left"), desktop.shows("right")),
        ("one".into(), "one".into())
    );
    adapter
        .apply("wallpaper/right", pictures[1].to_str().unwrap())
        .unwrap();
    assert_eq!(
        (desktop.shows("left"), desktop.shows("right")),
        ("one".into(), "two".into())
    );
    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(
        (desktop.shows("left"), desktop.shows("right")),
        ("old-left".into(), "old-right".into())
    );
}

#[test]
fn what_cannot_be_restored_is_named_and_the_rest_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone());
    let before = adapter.snapshot(WALLPAPER).unwrap();
    adapter
        .apply(WALLPAPER, pictures[0].to_str().unwrap())
        .unwrap();

    desktop.0.lock().unwrap().refuses = Some("left".to_owned());
    let error = adapter.restore(WALLPAPER, &before).unwrap_err();
    assert_eq!(error.kind, NativeErrorKind::PermissionDenied);
    assert_eq!(error.message, "display left: refused");
    assert_eq!(desktop.shows("right"), "old-right");

    desktop.0.lock().unwrap().shown.remove("left");
    let error = adapter.restore(WALLPAPER, &before).unwrap_err();
    assert_eq!(error.message, "display left: it is not attached");
}

#[test]
fn bad_values_and_settings_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let text = dir.path().join("notes.txt");
    fs::write(&text, "no picture").unwrap();
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone());
    for value in ["one.png", "/does/not/exist.png", text.to_str().unwrap(), ""] {
        assert!(adapter.apply(WALLPAPER, value).is_err(), "{value}");
    }
    let picture = pictures[0].to_str().unwrap();
    let kind = |setting: &str, adapter: &mut WallpaperAdapter<Desktop>| {
        adapter.apply(setting, picture).unwrap_err().kind
    };
    assert_eq!(
        kind("wallpaper/other", &mut adapter),
        NativeErrorKind::Unavailable
    );
    assert_eq!(kind("cursor", &mut adapter), NativeErrorKind::Unsupported);
    assert_eq!(kind(SLIDESHOW, &mut adapter), NativeErrorKind::Unsupported);
    assert_eq!(desktop.shows("left"), "old-left");

    let mut adapter = adapter.with_slideshows(None).unwrap();
    for value in [
        json!({ "everySeconds": 5, "pictures": pictures }),
        json!({ "everySeconds": 60, "pictures": [pictures[0]] }),
        json!({ "everySeconds": 60, "pictures": [pictures[0], "gone.png"] }),
        json!({ "daily": [] }),
        json!({ "daily": [{ "from": "24:00", "picture": pictures[0] }] }),
        json!({ "daily": [{ "from": "7:00", "picture": pictures[0] }], "run": "calc" }),
    ] {
        assert!(
            adapter.apply(SLIDESHOW, &value.to_string()).is_err(),
            "{value}"
        );
    }
    assert_eq!(desktop.shows("left"), "old-left");
}

#[test]
fn a_slideshow_advances_pauses_and_gives_the_old_wallpaper_back() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone())
        .with_slideshows(None)
        .unwrap();
    let control = adapter.slideshows().unwrap();

    let before = adapter.snapshot("slideshow/left").unwrap();
    let value = json!({ "everySeconds": 10, "pictures": pictures }).to_string();
    adapter.apply("slideshow/left", &value).unwrap();
    assert_eq!(desktop.shows("left"), "one");
    fs::remove_file(&pictures[1]).unwrap();
    // The second picture is gone, so the first one stays until the third.
    control.pause();
    std::thread::sleep(Duration::from_secs(11));
    assert_eq!(desktop.shows("left"), "one");
    assert!(
        control.last_error().is_none(),
        "nothing happens while paused"
    );
    control.resume();
    desktop.waits_for("left", "three");
    assert!(control.last_error().is_some());
    assert_eq!(desktop.shows("right"), "old-right");

    adapter.restore("slideshow/left", &before).unwrap();
    assert_eq!(desktop.shows("left"), "old-left");

    adapter.apply(SLIDESHOW, &value).unwrap_err();
    let two = json!({ "everySeconds": 10, "pictures": [pictures[0], pictures[2]] }).to_string();
    adapter.apply(SLIDESHOW, &two).unwrap();
    assert_eq!(desktop.shows("right"), "one");
    control.stop().unwrap();
    assert_eq!(desktop.shows("left"), "old-left");
    assert_eq!(desktop.shows("right"), "old-right");
}

#[test]
fn a_daily_schedule_shows_the_picture_of_the_hour() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone())
        .with_slideshows(None)
        .unwrap();
    let day = json!({ "daily": [
        { "from": "19:30", "picture": pictures[1] },
        { "from": "07:00", "picture": pictures[0] },
    ] })
    .to_string();
    for (time, picture) in [
        (0, "two"),
        (7 * 3600 - 1, "two"),
        (7 * 3600, "one"),
        (19 * 3600 + 30 * 60, "two"),
        (86_399, "two"),
    ] {
        desktop.0.lock().unwrap().seconds = time;
        adapter.apply(SLIDESHOW, &day).unwrap();
        assert_eq!(desktop.shows("left"), picture, "{time}");
    }
    // One second before the change, the timer does the rest.
    desktop.0.lock().unwrap().seconds = 7 * 3600 - 1;
    adapter.apply(SLIDESHOW, &day).unwrap();
    desktop.0.lock().unwrap().seconds = 7 * 3600;
    desktop.waits_for("left", "one");
}

#[test]
fn a_slideshow_and_the_wallpaper_before_it_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let record = dir.path().join("slideshows.json");
    let desktop = Desktop::with_two_displays();
    let start = || {
        WallpaperAdapter::new("test.wallpaper", desktop.clone())
            .with_slideshows(Some(record.clone()))
            .unwrap()
    };
    let mut adapter = start();
    adapter.slideshows().unwrap().continue_saved().unwrap();
    let value = json!({ "everySeconds": 3600, "pictures": pictures }).to_string();
    adapter.apply("slideshow/left", &value).unwrap();
    drop(adapter);

    let mut adapter = start();
    let control = adapter.slideshows().unwrap();
    control.continue_saved().unwrap();
    assert_eq!(desktop.shows("left"), "one");
    // A still picture for that display ends it; a failed apply brings it back.
    let before = adapter.snapshot("wallpaper/left").unwrap();
    adapter
        .apply("wallpaper/left", pictures[2].to_str().unwrap())
        .unwrap();
    adapter.restore("wallpaper/left", &before).unwrap();
    assert_eq!(desktop.shows("left"), "one");
    control.stop().unwrap();
    assert_eq!(desktop.shows("left"), "old-left");
    drop(adapter);

    let adapter = start();
    adapter.slideshows().unwrap().continue_saved().unwrap();
    assert_eq!(desktop.shows("left"), "old-left");
}

/// The core rolls an interrupted apply back before the slideshows go on.
#[test]
fn a_crash_on_one_display_does_not_cost_another_one_its_wallpaper() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let start = || {
        WallpaperAdapter::new("test.wallpaper", desktop.clone())
            .with_slideshows(Some(dir.path().join("slideshows.json")))
            .unwrap()
    };
    let mut adapter = start();
    let value = json!({ "everySeconds": 3600, "pictures": pictures }).to_string();
    adapter.apply("slideshow/right", &value).unwrap();
    let journal = adapter.snapshot("wallpaper/left").unwrap();
    adapter
        .apply("wallpaper/left", pictures[2].to_str().unwrap())
        .unwrap();
    drop(adapter);

    let mut adapter = start();
    adapter.restore("wallpaper/left", &journal).unwrap();
    let control = adapter.slideshows().unwrap();
    control.continue_saved().unwrap();
    assert_eq!(desktop.shows("right"), "one");
    control.stop().unwrap();
    assert_eq!(desktop.shows("left"), "old-left");
    assert_eq!(desktop.shows("right"), "old-right");
}

/// A laptop that starts without its dock, or loses it.
#[test]
fn a_display_that_is_away_gets_its_wallpaper_when_it_is_back() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let start = || {
        WallpaperAdapter::new("test.wallpaper", desktop.clone())
            .with_slideshows(Some(dir.path().join("slideshows.json")))
            .unwrap()
    };
    let show = |display: &str, picture: &str| {
        let mut desk = desktop.0.lock().unwrap();
        desk.shown.insert(display.to_owned(), picture.to_owned());
    };
    let away = |display: &str| desktop.0.lock().unwrap().shown.remove(display).unwrap();
    let message = |result: Result<(), NativeError>| result.unwrap_err().message;
    let value = json!({ "everySeconds": 3600, "pictures": pictures }).to_string();
    let mut adapter = start();
    adapter.apply(SLIDESHOW, &value).unwrap();
    drop(adapter);

    // Away at the start: the other display goes on, and a change there does
    // not forget this one.
    let picture = away("left");
    show("right", "something-else");
    let mut adapter = start();
    let control = adapter.slideshows().unwrap();
    let gone = "display left: it is not attached";
    assert_eq!(message(control.continue_saved()), gone);
    assert_eq!(desktop.shows("right"), "one");
    adapter.apply("slideshow/right", &value).unwrap();
    drop(adapter);

    // Back at the next start: its slideshow goes on.
    show("left", "something-else");
    drop(control);
    let adapter = start();
    let control = adapter.slideshows().unwrap();
    control.continue_saved().unwrap();
    assert_eq!(desktop.shows("left"), "one");

    // Away when the slideshows end, and back before the next start.
    away("left");
    assert_eq!(message(control.stop()), gone);
    assert_eq!(desktop.shows("right"), "old-right");
    show("left", &picture);
    drop(adapter);
    let adapter = start();
    let control = adapter.slideshows().unwrap();
    control.continue_saved().unwrap();
    assert_eq!(desktop.shows("left"), "old-left");

    // Nothing is due any more, so the user's next wallpaper stays.
    show("left", "the-users");
    drop(adapter);
    let adapter = start();
    let control = adapter.slideshows().unwrap();
    control.continue_saved().unwrap();
    control.stop().unwrap();
    assert_eq!(desktop.shows("left"), "the-users");
}

/// Away at the start and back before the slideshows end; and a system that
/// refuses at the end.
#[test]
fn what_could_not_come_back_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let desktop = Desktop::with_two_displays();
    let start = || {
        WallpaperAdapter::new("test.wallpaper", desktop.clone())
            .with_slideshows(Some(dir.path().join("slideshows.json")))
            .unwrap()
    };
    let value = json!({ "everySeconds": 3600, "pictures": pictures }).to_string();
    let mut adapter = start();
    adapter.apply(SLIDESHOW, &value).unwrap();
    drop(adapter);

    let picture = desktop.0.lock().unwrap().shown.remove("left").unwrap();
    let adapter = start();
    let control = adapter.slideshows().unwrap();
    control.continue_saved().unwrap_err();
    desktop
        .0
        .lock()
        .unwrap()
        .shown
        .insert("left".to_owned(), picture);
    desktop.0.lock().unwrap().refuses = Some("right".to_owned());
    let error = control.stop().unwrap_err();
    assert_eq!(error.message, "display right: refused");
    assert_eq!(desktop.shows("left"), "old-left");
    assert_eq!(desktop.shows("right"), "one");
    desktop.0.lock().unwrap().refuses = None;
    control.stop().unwrap();
    assert_eq!(desktop.shows("right"), "old-right");
}

#[test]
fn a_damaged_record_is_put_aside_and_named_once() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let record = dir.path().join("slideshows.json");
    fs::write(&record, "").unwrap();
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone())
        .with_slideshows(Some(record.clone()))
        .unwrap();
    let control = adapter.slideshows().unwrap();
    let value = json!({ "everySeconds": 3600, "pictures": pictures }).to_string();
    adapter.apply("slideshow/left", &value).unwrap();
    control.continue_saved().unwrap_err();
    control.continue_saved().unwrap();
    assert!(record.with_extension("unreadable").exists());
    assert!(fs::read_to_string(&record).unwrap().contains("old-left"));
}

/// It may be the only copy of the wallpapers from before.
#[test]
fn a_damaged_record_that_cannot_be_put_aside_is_not_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let pictures = pictures(dir.path());
    let record = dir.path().join("slideshows.json");
    fs::write(&record, "damaged").unwrap();
    // A folder with something in it is in the way.
    let aside = record.with_extension("unreadable");
    fs::create_dir_all(aside.join("folder")).unwrap();
    let desktop = Desktop::with_two_displays();
    let mut adapter = WallpaperAdapter::new("test.wallpaper", desktop.clone())
        .with_slideshows(Some(record.clone()))
        .unwrap();
    let control = adapter.slideshows().unwrap();
    let value = json!({ "everySeconds": 3600, "pictures": pictures }).to_string();
    for _ in 0..2 {
        let error = adapter.apply("slideshow/left", &value).unwrap_err();
        assert!(error.message.contains("nor put aside"), "{error:?}");
        control.continue_saved().unwrap_err();
        control.stop().unwrap_err();
    }
    assert_eq!(desktop.shows("left"), "old-left");
    assert_eq!(fs::read_to_string(&record).unwrap(), "damaged");

    fs::remove_dir_all(&aside).unwrap();
    adapter.apply("slideshow/left", &value).unwrap();
    assert_eq!(fs::read_to_string(&aside).unwrap(), "damaged");
    assert!(fs::read_to_string(&record).unwrap().contains("old-left"));
}
