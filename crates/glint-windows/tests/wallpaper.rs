//! WIN-002, WIN-014 on the real desktop of the session: every test changes the
//! wallpaper and puts it back. Pictures are synthetic.
#![cfg(windows)]

mod support;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glint_core::{
    ApplyRequest, ApplyTarget, Daemon, HeadlessBackend, Runtime, RuntimeOptions, Shell,
    ShutdownReason,
};
use glint_installer::{FaultPoint, NativeAdapter, NativeChange};
use glint_platform::mock::MockAdapter;
use glint_storage::GlintPaths;
use glint_system::wallpaper::{SLIDESHOW, WALLPAPER, WallpaperAdapter, WallpaperBackend};
use glint_windows::{WALLPAPER_ADAPTER, WindowsWallpaper};
use support::{picture, powershell};

/// There is one desktop.
fn desktop() -> MutexGuard<'static, ()> {
    static DESKTOP: Mutex<()> = Mutex::new(());
    DESKTOP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What every display shows.
fn shown() -> Vec<String> {
    let displays = WindowsWallpaper.displays().unwrap();
    assert!(!displays.is_empty());
    displays
        .iter()
        .map(|display| WindowsWallpaper.get(display).unwrap())
        .collect()
}

fn all(picture: &Path) -> Vec<String> {
    vec![picture.to_str().unwrap().to_owned(); WindowsWallpaper.displays().unwrap().len()]
}

fn adapter() -> WallpaperAdapter<WindowsWallpaper> {
    WallpaperAdapter::new(WALLPAPER_ADAPTER, WindowsWallpaper)
}

#[test]
fn set_then_restore_brings_back_the_wallpaper_of_each_monitor() {
    let _desktop = desktop();
    let dir = tempfile::tempdir().unwrap();
    let red = picture(dir.path(), "red.bmp", [0, 0, 255]);
    let blue = picture(dir.path(), "blue.bmp", [255, 0, 0]);
    let first = shown();
    println!("{} display(s), before: {first:?}", first.len());
    let mut adapter = adapter();
    let before = adapter.snapshot(WALLPAPER).unwrap();

    adapter.apply(WALLPAPER, red.to_str().unwrap()).unwrap();
    assert_eq!(shown(), all(&red));
    // Another program's view of it.
    let registry = powershell("(Get-ItemProperty 'HKCU:\\Control Panel\\Desktop').WallPaper");
    println!("registry: {registry}");

    let display = WindowsWallpaper.displays().unwrap()[0].clone();
    let one = format!("{WALLPAPER}/{display}");
    let red_there = adapter.snapshot(&one).unwrap();
    adapter.apply(&one, blue.to_str().unwrap()).unwrap();
    let mut expected = all(&red);
    expected[0] = blue.to_str().unwrap().to_owned();
    assert_eq!(shown(), expected);
    adapter.restore(&one, &red_there).unwrap();
    assert_eq!(shown(), all(&red));

    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(shown(), first);
}

#[test]
fn a_plain_background_comes_back_too() {
    let _desktop = desktop();
    let dir = tempfile::tempdir().unwrap();
    let red = picture(dir.path(), "red.bmp", [0, 0, 255]);
    let first = shown();
    let mut adapter = adapter();
    let before = adapter.snapshot(WALLPAPER).unwrap();
    for display in WindowsWallpaper.displays().unwrap() {
        WindowsWallpaper.restore(&display, "").unwrap();
    }
    let plain = adapter.snapshot(WALLPAPER).unwrap();
    adapter.apply(WALLPAPER, red.to_str().unwrap()).unwrap();
    adapter.restore(WALLPAPER, &plain).unwrap();
    assert!(shown().iter().all(String::is_empty));
    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(shown(), first);
}

/// The whole core on the real wallpaper; surfaces and capabilities are fake.
fn core(paths: &GlintPaths, crash: Option<FaultPoint>) -> Runtime<Daemon, Shell<HeadlessBackend>> {
    let mut daemon = Daemon::new(MockAdapter::new("test")).with_native_adapter(adapter());
    if let Some(crash) = crash {
        daemon = daemon.with_fault_injector(move |point: FaultPoint| point == crash);
    }
    Runtime::new(
        daemon,
        Shell::new(HeadlessBackend::new()),
        RuntimeOptions::with_paths(paths.clone()),
    )
}

fn request(changes: &[(&str, &str)]) -> ApplyRequest {
    changes.iter().fold(
        ApplyRequest::new(ApplyTarget::Theme("default".into())).allow_partial(),
        |request, (setting, picture)| {
            request.with_native(NativeChange::new(WALLPAPER_ADAPTER, *setting, *picture))
        },
    )
}

#[test]
fn a_failure_or_a_crash_while_applying_restores_the_wallpaper() {
    let _desktop = desktop();
    let dir = tempfile::tempdir().unwrap();
    let red = picture(dir.path(), "red.bmp", [0, 0, 255]);
    let red = red.to_str().unwrap();
    let paths = GlintPaths::under_root(dir.path().join("glint")).unwrap();
    let first = shown();
    let one = format!("{WALLPAPER}/{}", WindowsWallpaper.displays().unwrap()[0]);

    let mut runtime = core(&paths, None);
    runtime.start().unwrap();
    // Not without the user's approval.
    let refused = runtime.apply_profile(request(&[(WALLPAPER, red)]), &mut |_| false);
    println!("not approved: {}", refused.unwrap_err());
    assert_eq!(shown(), first);
    // The first change works, the second does not.
    let failed = runtime.apply_profile(
        request(&[(WALLPAPER, red), (&one, "C:\\missing.png")]),
        &mut |_| true,
    );
    println!("failed: {}", failed.unwrap_err());
    assert_eq!(shown(), first);
    runtime.shutdown(ShutdownReason::Requested).unwrap();

    // The process ends right after Windows took the picture.
    let mut runtime = core(&paths, Some(FaultPoint::ApplyAfterNative(0)));
    runtime.start().unwrap();
    let crashed = runtime.apply_profile(request(&[(WALLPAPER, red)]), &mut |_| true);
    println!("crashed: {}", crashed.unwrap_err());
    drop(runtime);
    assert_eq!(shown(), all(Path::new(red)), "the crash left it changed");
    let mut runtime = core(&paths, None);
    runtime.start().unwrap();
    assert_eq!(shown(), first);

    // And a change that is approved and works stays, until it is taken back.
    let before = adapter().snapshot(WALLPAPER).unwrap();
    runtime
        .apply_profile(request(&[(WALLPAPER, red)]), &mut |_| true)
        .unwrap();
    assert_eq!(shown(), all(Path::new(red)));
    runtime.shutdown(ShutdownReason::Requested).unwrap();
    adapter().restore(WALLPAPER, &before).unwrap();
    assert_eq!(shown(), first);
}

#[test]
fn a_slideshow_advances_on_its_timer_and_ends_with_the_old_wallpaper() {
    let _desktop = desktop();
    let dir = tempfile::tempdir().unwrap();
    let red = picture(dir.path(), "red.bmp", [0, 0, 255]);
    let blue = picture(dir.path(), "blue.bmp", [255, 0, 0]);
    let first = shown();
    let mut adapter = adapter()
        .with_slideshows(Some(dir.path().join("slideshows.json")))
        .unwrap();
    let control = adapter.slideshows().unwrap();
    let slideshow = serde_json::json!({ "everySeconds": 10, "pictures": [red, blue] });
    let started = Instant::now();
    adapter.apply(SLIDESHOW, &slideshow.to_string()).unwrap();
    assert_eq!(shown(), all(&red));
    while shown() != all(&blue) {
        assert!(started.elapsed() < Duration::from_secs(40), "no change");
        std::thread::sleep(Duration::from_millis(100));
    }
    let took = started.elapsed();
    println!("the second picture came after {took:?}");
    assert!(took >= Duration::from_secs(9), "{took:?}");

    // Glint is switched off: nothing changes.
    control.pause();
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(shown(), all(&blue));
    control.resume();
    while shown() != all(&red) {
        assert!(started.elapsed() < Duration::from_secs(90), "no change");
        std::thread::sleep(Duration::from_millis(100));
    }
    control.stop().unwrap();
    assert_eq!(shown(), first);

    // The time of day comes from Windows.
    let day = serde_json::json!({ "daily": [{ "from": "00:00", "picture": blue }] });
    adapter.apply(SLIDESHOW, &day.to_string()).unwrap();
    assert_eq!(shown(), all(&blue));
    control.stop().unwrap();
    assert_eq!(shown(), first);
    assert!(control.last_error().is_none());
}
