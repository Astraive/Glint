//! WIN-003, WIN-004, WIN-005, WIN-008: real windows with real WebView2 pages on the
//! desktop of this session. The themes are synthetic. It moves the work area,
//! changes the resolution and takes the keyboard for a moment.
//!
//! The same with the real core and the default theme:
//! `apps/daemon/e2e/windows-surfaces.ps1`.
#![cfg(windows)]

#[path = "../../glint-renderer/tests/support/mod.rs"]
mod themes;

mod support;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use glint_installer::InstalledPackage;
use glint_schema::parse_tokens;
use glint_surfaces::{
    BackendErrorKind, ContentSource, SurfaceBackend, SurfaceContent, SurfaceDefinition,
    SurfaceEvent, SurfaceLayer,
};
use glint_windows::WindowsHost;
use serde_json::{Value, json};
use themes::{ENTRY, Home};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, ENUM_CURRENT_SETTINGS,
    ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, EnumWindows, GWL_EXSTYLE, GetClassNameW,
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, SPI_GETWORKAREA, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, ShowWindow, SystemParametersInfoW,
    WINDOW_EX_STYLE, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, PCWSTR, w};

const PATIENCE: Duration = Duration::from_secs(60);
const TOKENS: &str = include_str!("../../../tests/package-fixtures/tokens/base.json");

/// One test at a time: there is one desktop.
fn desktop() -> MutexGuard<'static, ()> {
    static DESKTOP: Mutex<()> = Mutex::new(());
    DESKTOP.lock().unwrap_or_else(PoisonError::into_inner)
}

fn content(package: &InstalledPackage) -> Arc<SurfaceContent> {
    Arc::new(SurfaceContent {
        release: package.release().unwrap(),
        name: "Fixture".to_owned(),
        source: ContentSource::Installed {
            archive: package.archive_path.clone(),
            root: package.path.clone(),
        },
        surfaces: ["panel".to_owned()].into(),
        declared: Default::default(),
        granted: Default::default(),
        tokens: parse_tokens(TOKENS).unwrap(),
    })
}

fn surface(id: &str, mut value: Value) -> SurfaceDefinition {
    value["entry"] = json!(ENTRY);
    SurfaceDefinition::parse(id, &value).unwrap()
}

/// The work area of the primary display as left, top, right, bottom.
fn work_area() -> [i32; 4] {
    let mut area = RECT::default();
    // SAFETY: this action writes one RECT.
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut area).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .unwrap();
    [area.left, area.top, area.right, area.bottom]
}

/// A window of the test's own thread answers what Windows asks it.
fn answer_windows() {
    let mut message = MSG::default();
    // SAFETY: a valid out-pointer and the message that was just received.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "not in time: {what}");
        answer_windows();
        thread::sleep(Duration::from_millis(20));
    }
}

/// Glint's surface windows in this process, with their rectangles.
fn windows() -> Vec<(HWND, bool, RECT)> {
    unsafe extern "system" fn found(window: HWND, list: LPARAM) -> BOOL {
        let (mut process, mut name) = (0, [0_u16; 64]);
        // SAFETY: out-pointers of this function, and the caller's vector.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            let length = GetClassNameW(window, &mut name) as usize;
            if process == std::process::id()
                && String::from_utf16_lossy(&name[..length]) == "GlintSurface"
            {
                let mut rect = RECT::default();
                let _ = GetWindowRect(window, &mut rect);
                (*(list.0 as *mut Vec<(HWND, bool, RECT)>)).push((
                    window,
                    IsWindowVisible(window).as_bool(),
                    rect,
                ));
            }
        }
        true.into()
    }
    let mut list = Vec::new();
    // SAFETY: the callback gets the vector that outlives this call.
    let _ = unsafe { EnumWindows(Some(found), LPARAM(&raw mut list as isize)) };
    list
}

/// Loads every page that asks, with `script` in front of it, and keeps the rest.
struct Pages<'a> {
    host: WindowsHost,
    script: &'a str,
    seen: Vec<SurfaceEvent>,
}

impl<'a> Pages<'a> {
    fn new(data: &tempfile::TempDir, script: &'a str) -> Self {
        Self {
            host: WindowsHost::start(data.path()).unwrap(),
            script,
            seen: Vec::new(),
        }
    }

    fn turn(&mut self) {
        answer_windows();
        for event in self.host.events() {
            if let SurfaceEvent::PageWanted { page, .. } = &event {
                self.host.load(page, self.script).unwrap();
            }
            self.seen.push(event);
        }
    }

    fn wait<T>(&mut self, what: &str, find: impl Fn(&SurfaceEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.turn();
            if let Some(at) = self.seen.iter().position(|event| find(event).is_some()) {
                return find(&self.seen.remove(at)).unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "not in time: {what}; {:#?}",
                self.seen
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn message(&mut self, from: &str, prefix: &str) -> String {
        self.wait(prefix, |event| match event {
            SurfaceEvent::Message { page, text } if page == from => {
                text.strip_prefix(prefix).map(str::to_owned)
            }
            _ => None,
        })
    }
}

#[test]
fn a_bar_takes_its_edge_and_gives_it_back() {
    let _desktop = desktop();
    let home = Home::new();
    let content = content(&home.install("fixture.bar", &[]));
    let data = tempfile::tempdir().unwrap();
    let before = work_area();
    let mut host = WindowsHost::start(data.path()).unwrap();
    let bar = |id, anchor, height| {
        surface(
            id,
            json!({
                "placement": { "kind": "edge", "anchor": anchor, "height": height },
                "behavior": { "reserveWorkArea": true },
            }),
        )
    };
    let (panel, dock) = (bar("panel", "top", 40), bar("dock", "bottom", 60));

    host.create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    assert_eq!(work_area(), before, "a hidden bar takes nothing");
    assert!(host.show("panel").unwrap().reserves_work_area);
    until("the top edge is taken", || work_area()[1] > before[1]);
    let with_panel = work_area();
    println!("work area {before:?}, with a panel {with_panel:?}");
    assert_eq!(with_panel[3], before[3], "the taskbar stays");
    let height = with_panel[1] - before[1];
    let (_, visible, rect) = windows()[0];
    assert!(visible);
    assert_eq!((rect.bottom - rect.top, rect.top), (height, before[1]));

    // Beside Explorer's taskbar, not over it.
    host.create(&dock, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    assert!(host.show("dock").unwrap().reserves_work_area);
    until("the bottom edge is taken", || work_area()[3] < before[3]);
    let with_both = work_area();
    println!("with a dock {with_both:?}");
    assert_eq!(with_both[1], with_panel[1]);
    host.destroy("dock").unwrap();
    until("the dock is gone", || work_area() == with_panel);

    // Showing twice reserves once.
    assert!(host.show("panel").unwrap().reserves_work_area);
    assert_eq!(work_area(), with_panel);
    host.hide("panel").unwrap();
    until("a hidden bar gives its edge back", || work_area() == before);
    host.show("panel").unwrap();
    until("it takes it again", || work_area() == with_panel);

    // What a process does that has to end at once, from another thread.
    thread::spawn(glint_windows::release_reservations)
        .join()
        .unwrap();
    until("everything is given back", || work_area() == before);
    host.show("panel").unwrap();
    until("and can be taken again", || work_area() == with_panel);

    drop(host);
    until("a closed host leaves nothing", || work_area() == before);
    assert!(windows().is_empty());
}

/// Every way out that a page has, from inside a product window.
const ESCAPES: &str = r#"(() => {
  const post = (text) => window.chrome.webview.postMessage(text);
  post('ready:' + location.pathname);
  if (window.RTCPeerConnection) post('leak:webrtc');
  window.addEventListener('beforeprint', () => post('leak:print'));
  window.addEventListener('load', async () => {
    window.print();
    try { (0, eval)('1'); post('leak:eval'); } catch {}
    await fetch('https://example.com/', { mode: 'no-cors' }).then(() => post('leak:fetch'), () => {});
    window.open('https://example.com/');
    location.href = 'https://example.com/?secret';
    setTimeout(() => { location.href = 'mailto:someone@example.com'; }, 200);
    setTimeout(() => post('still:' + location.pathname), 1500);
  });
})();"#;

#[test]
fn a_page_stays_in_its_window_and_the_window_goes_with_the_host() {
    let _desktop = desktop();
    let home = Home::new();
    let package = home.install(
        "fixture.page",
        &[(
            "dist/panel/other.html",
            "<!doctype html><title>Other</title>",
        )],
    );
    let content = content(&package);
    let data = tempfile::tempdir().unwrap();
    let mut pages = Pages::new(&data, ESCAPES);
    let panel = surface(
        "panel",
        json!({ "placement": { "kind": "edge", "anchor": "top" } }),
    );
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    pages.host.show("panel").unwrap();
    let path = format!("/{ENTRY}");
    assert_eq!(pages.message("panel", "ready:"), path);
    assert_eq!(pages.message("panel", "still:"), path);
    let leaks: Vec<_> = pages
        .seen
        .iter()
        .filter(|event| matches!(event, SurfaceEvent::Message { text, .. } if text.starts_with("leak:")))
        .collect();
    assert!(leaks.is_empty(), "{leaks:?}");

    // Its own pages are allowed, but each new document gets a script of its own:
    // the host stops the navigation and asks for one.
    pages.script = "(() => {
      window.chrome.webview.postMessage('ready:' + location.pathname);
      if (!location.pathname.endsWith('other.html')) location.href = 'other.html';
    })();";
    pages.host.hide("panel").unwrap();
    pages.host.destroy("panel").unwrap();
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    assert_eq!(pages.message("panel", "ready:"), path);
    assert_eq!(pages.message("panel", "ready:"), "/dist/panel/other.html");

    // So does the same document once more, whatever its address says by then.
    pages.script = "(() => {
      window.chrome.webview.postMessage('first:');
      location.hash = 'part';
      setTimeout(() => location.reload(), 200);
    })();";
    pages.host.destroy("panel").unwrap();
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    pages.message("panel", "first:");
    pages.script = "window.chrome.webview.postMessage('second:' + location.pathname)";
    assert_eq!(pages.message("panel", "second:"), path);

    // A page that never comes back does not hold up its window.
    pages.script = "window.chrome.webview.postMessage('hangs:'); for (;;) {}";
    pages.host.destroy("panel").unwrap();
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    pages.host.show("panel").unwrap();
    pages.message("panel", "hangs:");
    let start = Instant::now();
    pages.host.hide("panel").unwrap();
    pages.host.show("panel").unwrap();
    pages.host.destroy("panel").unwrap();
    println!(
        "hidden, shown and closed while the page hangs in {:?}",
        start.elapsed()
    );
    assert!(start.elapsed() < Duration::from_secs(5));

    // What is not possible here says so before a window opens.
    let below = surface("desktop", json!({}));
    let error = pages
        .host
        .create(&below, SurfaceLayer::BelowWindows, Some(&content))
        .unwrap_err();
    assert_eq!(error.kind, BackendErrorKind::Unsupported);
    let error = pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, None)
        .unwrap_err();
    assert_eq!(error.kind, BackendErrorKind::Failure);

    // No hidden window stays behind to catch clicks.
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    drop(pages);
    assert!(windows().is_empty());
}

/// Has the page click a link that downloads, as soon as it is there.
const DOWNLOAD: &str = r#"(() => {
  const post = (text) => window.chrome.webview.postMessage(text);
  window.addEventListener('load', () => {
    const link = document.createElement('a');
    link.download = 'glint-test-update.exe';
    link.href = HREF;
    document.body.append(link);
    link.click();
    setTimeout(() => post('still:' + location.pathname), 3000);
  });
})();"#;

/// What is in the folder that this user's downloads go to.
fn downloads() -> BTreeSet<OsString> {
    let folder = PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("Downloads");
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

#[test]
fn a_page_saves_no_file() {
    let _desktop = desktop();
    let home = Home::new();
    let content = content(&home.install("fixture.saves", &[("assets/file.txt", "a file")]));
    let panel = surface(
        "panel",
        json!({ "placement": { "kind": "edge", "anchor": "top" } }),
    );
    let before = downloads();
    for (what, href) in [
        ("made by the page", "URL.createObjectURL(new Blob(['MZ']))"),
        ("of the package", "'/assets/file.txt'"),
    ] {
        let data = tempfile::tempdir().unwrap();
        let script = DOWNLOAD.replace("HREF", href);
        let mut pages = Pages::new(&data, &script);
        pages
            .host
            .create(&panel, SurfaceLayer::WithWindows, Some(&content))
            .unwrap();
        pages.host.show("panel").unwrap();
        assert_eq!(pages.message("panel", "still:"), format!("/{ENTRY}"));
        assert_eq!(downloads(), before, "a file {what} was saved");
    }
}

/// The size of the primary display, and the modes that it can have.
fn modes() -> (DEVMODEW, Vec<DEVMODEW>) {
    let read = |which| {
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: no name means the display of this thread; one out-pointer.
        unsafe { EnumDisplaySettingsW(PCWSTR::null(), which, &mut mode) }
            .as_bool()
            .then_some(mode)
    };
    let all = (0..).map_while(|index| read(ENUM_DISPLAY_SETTINGS_MODE(index)));
    (read(ENUM_CURRENT_SETTINGS).unwrap(), all.collect())
}

/// Changes the mode until the next restart or `None`.
fn change_mode(mode: Option<&DEVMODEW>) -> bool {
    // SAFETY: a mode that Windows listed, for the display of this thread.
    let result = unsafe {
        ChangeDisplaySettingsExW(
            PCWSTR::null(),
            mode.map(std::ptr::from_ref),
            None,
            CDS_TYPE(0),
            None,
        )
    };
    result == DISP_CHANGE_SUCCESSFUL
}

#[test]
fn a_new_resolution_moves_the_bar_and_is_reported() {
    let _desktop = desktop();
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            change_mode(None);
        }
    }
    let home = Home::new();
    let content = content(&home.install("fixture.modes", &[]));
    let data = tempfile::tempdir().unwrap();
    let mut pages = Pages::new(&data, "window.chrome.webview.postMessage('ready:');");
    let panel = surface(
        "panel",
        json!({
            "placement": { "kind": "edge", "anchor": "top", "height": 40 },
            "behavior": { "reserveWorkArea": true },
        }),
    );
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    pages.host.show("panel").unwrap();
    pages.message("panel", "ready:");
    let before = (windows()[0].2, work_area());

    let (now, all) = modes();
    let Some(other) = all.iter().find(|mode| {
        mode.dmPelsWidth != now.dmPelsWidth
            && mode.dmPelsWidth >= 800
            && mode.dmBitsPerPel == now.dmBitsPerPel
    }) else {
        println!("this display has one mode only: nothing to see");
        return;
    };
    let _restore = Restore;
    assert!(change_mode(Some(other)));
    let width = other.dmPelsWidth as i32;
    println!("{} pixels wide, then {width}", now.dmPelsWidth);
    let reported = pages.wait("the new display", |event| match event {
        SurfaceEvent::Displays(topology) => Some(topology.displays[0].clone()),
        _ => None,
    });
    println!("{reported:?}");
    until("the bar has the new width", || {
        let rect = windows()[0].2;
        (rect.left, rect.right) == (0, width)
    });
    // The page is told its new size with a new document.
    pages.message("panel", "ready:");
    assert_eq!(work_area()[1], before.1[1], "it still has its edge");

    change_mode(None);
    until("everything is back", || {
        (windows()[0].2, work_area()) == before
    });
    drop(pages);
}

/// Kills the renderer processes of this WebView2 data folder, as a crash would.
fn kill_renderers(data: &tempfile::TempDir) {
    let folder = data
        .path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let script = format!(
        "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | \
         Where-Object {{ $_.CommandLine -like '*{folder}*' -and $_.CommandLine -like '*--type=renderer*' }} | \
         ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force; $_.ProcessId }}"
    );
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    println!("ended: {}", String::from_utf8_lossy(&output.stdout).trim());
    assert!(!output.stdout.is_empty(), "no renderer process");
}

#[test]
fn a_crashed_page_is_reported_and_comes_back() {
    let _desktop = desktop();
    let home = Home::new();
    let content = content(&home.install("fixture.crash", &[]));
    let data = tempfile::tempdir().unwrap();
    let mut pages = Pages::new(
        &data,
        "window.chrome.webview.postMessage('ready:' + location.pathname);",
    );
    let panel = surface(
        "panel",
        json!({ "placement": { "kind": "edge", "anchor": "top" } }),
    );
    pages
        .host
        .create(&panel, SurfaceLayer::WithWindows, Some(&content))
        .unwrap();
    pages.host.show("panel").unwrap();
    for _ in 0..2 {
        pages.message("panel", "ready:");
        kill_renderers(&data);
        let reason = pages.wait("the crash", |event| match event {
            SurfaceEvent::RendererGone { page, reason } if page == "panel" => Some(reason.clone()),
            _ => None,
        });
        println!("reported: {reason}");
        // The window is still there; the core gives it the next document.
        assert_eq!(windows().len(), 1);
        pages.host.load("panel", pages.script).unwrap();
    }
    pages.message("panel", "ready:");
}

fn in_front() -> HWND {
    // SAFETY: only reads a state.
    unsafe { GetForegroundWindow() }
}

#[test]
fn only_a_popup_takes_the_keyboard_and_escape_closes_it() {
    let _desktop = desktop();
    let home = Home::new();
    let content = content(&home.install("fixture.popup", &[]));
    let data = tempfile::tempdir().unwrap();
    let mut pages = Pages::new(
        &data,
        "window.chrome.webview.postMessage('ready:');
         // Escape is not a page's to keep.
         addEventListener('keydown', (event) => event.stopImmediatePropagation(), true);",
    );

    // Somebody is typing somewhere. This process stays in front from here on.
    support::allow_foreground();
    // SAFETY: a plain window of a system class on this thread.
    let editor = unsafe {
        let editor = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Glint test: an editor"),
            WS_OVERLAPPEDWINDOW,
            300,
            300,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(editor, SW_SHOW);
        let _ = SetForegroundWindow(editor);
        editor
    };
    until("the editor is in front", || in_front() == editor);

    let toast = surface(
        "notification",
        json!({ "placement": { "width": 300, "height": 80 } }),
    );
    pages
        .host
        .create(&toast, SurfaceLayer::AboveWindows, Some(&content))
        .unwrap();
    pages.host.show("notification").unwrap();
    pages.message("notification", "ready:");
    let (window, visible, rect) = windows()[0];
    // SAFETY: only reads a style.
    let style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32);
    assert!(visible && style.contains(WS_EX_TOPMOST), "{rect:?}");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(in_front(), editor, "a notification took the focus");
    // It goes by itself (5 s in the catalog).
    pages.wait("its time is up", |event| {
        matches!(event, SurfaceEvent::Dismissed { page } if page == "notification").then_some(())
    });
    pages.host.hide("notification").unwrap();
    assert_eq!(in_front(), editor);

    let popup = surface(
        "control-center",
        json!({ "placement": { "width": 300, "height": 300 } }),
    );
    pages
        .host
        .create(&popup, SurfaceLayer::AboveWindows, Some(&content))
        .unwrap();
    pages.message("control-center", "ready:");
    assert_eq!(in_front(), editor, "a hidden popup took the focus");
    let dismissed = |event: &SurfaceEvent| {
        matches!(event, SurfaceEvent::Dismissed { page } if page == "control-center").then_some(())
    };
    pages.host.show("control-center").unwrap();
    until("the popup is in front", || in_front() != editor);
    thread::sleep(Duration::from_millis(500));
    support::escape();
    pages.wait("Escape", dismissed);
    pages.host.hide("control-center").unwrap();

    // A click beside it, here on the editor.
    pages.host.show("control-center").unwrap();
    until("the popup is in front again", || in_front() != editor);
    // SAFETY: the window of this thread.
    let _ = unsafe { SetForegroundWindow(editor) };
    pages.wait("a click beside it", dismissed);

    drop(pages);
    // SAFETY: the window of this thread.
    unsafe { DestroyWindow(editor) }.unwrap();
}
