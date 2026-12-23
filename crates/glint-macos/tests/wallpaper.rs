//! MAC-003 on the real desktop of the session: changes the wallpaper of every
//! display and puts it back. The picture is synthetic. AppKit wants the main
//! thread, so this has no test harness. The adapter over a fake desktop is
//! tested in `glint-system`.

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("not a Mac: nothing was tested");
}

#[cfg(target_os = "macos")]
fn main() {
    use glint_installer::{NativeAdapter, NativeErrorKind};
    use glint_macos::{MacosWallpaper, WALLPAPER_ADAPTER};
    use glint_system::wallpaper::{WALLPAPER, WallpaperAdapter, WallpaperBackend};

    let shown = || -> Vec<String> {
        let displays = MacosWallpaper.displays().unwrap();
        displays
            .iter()
            .map(|display| MacosWallpaper.get(display).unwrap())
            .collect()
    };
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("synthetic.bmp");
    std::fs::write(&picture, bitmap()).unwrap();
    let picture = picture.to_str().unwrap();

    let first = shown();
    println!("{} display(s), before: {first:?}", first.len());
    assert!(!first.is_empty());
    let mut adapter = WallpaperAdapter::new(WALLPAPER_ADAPTER, MacosWallpaper);
    let before = adapter.snapshot(WALLPAPER).unwrap();
    adapter.apply(WALLPAPER, picture).unwrap();
    let changed = shown();
    println!("changed: {changed:?}");
    assert!(changed.iter().all(|state| state.contains("synthetic.bmp")));
    // The user's own colour beside a small picture.
    let display = &MacosWallpaper.displays().unwrap()[0];
    let picture = std::fs::canonicalize(picture).unwrap();
    let own = serde_json::json!({
        "path": picture, "scaling": 2, "clipping": false, "fill": [10, 120, 30, 255],
    });
    MacosWallpaper.restore(display, &own.to_string()).unwrap();
    let now: serde_json::Value =
        serde_json::from_str(&MacosWallpaper.get(display).unwrap()).unwrap();
    println!("with a colour: {now}");
    assert_eq!(now, own);

    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(shown(), first);

    // A picture that is gone could not come back, so it is no snapshot.
    let lost = dir.path().join("lost.bmp");
    std::fs::write(&lost, bitmap()).unwrap();
    adapter.apply(WALLPAPER, lost.to_str().unwrap()).unwrap();
    std::fs::remove_file(&lost).unwrap();
    println!("lost: {}", adapter.snapshot(WALLPAPER).unwrap_err());
    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(shown(), first);
    let picture = picture.to_str().unwrap();

    let gone = adapter.apply("wallpaper/0", picture).unwrap_err();
    assert_eq!(gone.kind, NativeErrorKind::Unavailable);
    // Away from the main thread it says so instead of crashing.
    let elsewhere = std::thread::spawn(|| MacosWallpaper.displays().unwrap_err());
    println!("other thread: {}", elsewhere.join().unwrap());
    println!("wallpaper: set, read back and restored");
}

/// A 24-bit bitmap of 2 by 2 red pixels.
#[cfg(target_os = "macos")]
fn bitmap() -> Vec<u8> {
    let mut bytes = b"BM".to_vec();
    for number in [70u32, 0, 54, 40, 2, 2] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend([1, 0, 24, 0]);
    for number in [0u32, 16, 0, 0, 0, 0] {
        bytes.extend(number.to_le_bytes());
    }
    for _row in 0..2 {
        bytes.extend([0, 0, 255, 0, 0, 255, 0, 0]);
    }
    bytes
}
