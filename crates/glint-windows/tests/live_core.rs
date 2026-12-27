//! WIN-004, WIN-013, RND-003, RND-004: the real core with real windows. A theme
//! that asks for too much, one that crashes and one that hangs; the default theme
//! comes back every time. The themes are synthetic.
#![cfg(windows)]

mod support;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use glint_core::{
    Daemon, PlatformSession, Runtime, RuntimeOptions, Shell, ShutdownReason, ShutdownSignal,
    ThemeOperation, operation_channel,
};
use glint_platform::mock::MockAdapter;
use glint_platform::{Availability, Capability, CapabilityId, IntegrationEffect};
use glint_storage::GlintPaths;
use glint_windows::{GlobalShortcut, RECOVERY_SHORTCUT, WindowsHost};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible,
};
use windows::core::BOOL;

const GOOD: u32 = 0x00_c8_53;

/// `shell.safe_mode_after_crashes`, unless the user changes it.
const CRASHES: usize = 5;

/// Asks for something the theme has not declared and paints the answer.
const ASKS: &str = "
glintHost.onmessage = (text) => {
  const answer = JSON.parse(text);
  if (answer.requestId !== 'r') return;
  const refused = answer.error?.kind === 'permission-denied';
  document.body.style.background = refused ? '#00c853' : '#d50000';
};
glintHost.post(JSON.stringify({
  version: 1, requestId: 'r', method: 'system.audio.set', params: { percent: 10 },
}));";

/// Shows itself and never does anything again.
const HANGS: &str = "
document.body.style.background = '#00c853';
setTimeout(() => { for (;;) {} }, 1000);";

fn write_theme(dir: &Path, script: &str) {
    let manifest = r#"{
  "schemaVersion": 1, "kind": "theme", "id": "dev.example.live", "name": "Live", "version": "1.0.0",
  "author": { "name": "Fixture Author" }, "license": "MIT",
  "compatibility": { "glint": ">=0.0.0", "platforms": ["windows"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
  "surfaces": { "panel": { "entry": "dist/panel.html" } }
}"#;
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(dir.join("glint.json"), manifest).unwrap();
    fs::write(dir.join("dist/panel.js"), script).unwrap();
    fs::write(
        dir.join("dist/panel.html"),
        "<!doctype html><html><body><script src=\"panel.js\"></script></body></html>",
    )
    .unwrap();
}

/// The visible surfaces of this process: window title and rectangle.
fn shown() -> Vec<(String, RECT)> {
    unsafe extern "system" fn found(window: HWND, list: LPARAM) -> BOOL {
        let (mut process, mut name, mut title) = (0, [0_u16; 64], [0_u16; 128]);
        let mut rect = RECT::default();
        // SAFETY: out-pointers of this function, and the caller's vector.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            let name_length = GetClassNameW(window, &mut name) as usize;
            if process == std::process::id()
                && IsWindowVisible(window).as_bool()
                && String::from_utf16_lossy(&name[..name_length]) == "GlintSurface"
            {
                let title_length = GetWindowTextW(window, &mut title) as usize;
                let _ = GetWindowRect(window, &mut rect);
                (*(list.0 as *mut Vec<(String, RECT)>))
                    .push((String::from_utf16_lossy(&title[..title_length]), rect));
            }
        }
        true.into()
    }
    let mut list = Vec::new();
    // SAFETY: the callback gets the vector that outlives this call.
    let _ = unsafe { EnumWindows(Some(found), LPARAM(&raw mut list as isize)) };
    list
}

/// The color on the screen a little inside the left end of a window.
fn color(at: &RECT) -> u32 {
    // SAFETY: the screen's own device context, given back at once.
    let color = unsafe {
        let screen = GetDC(None);
        let color = GetPixel(screen, at.left + 40, (at.top + at.bottom) / 2);
        ReleaseDC(None, screen);
        color.0
    };
    (color & 0xff) << 16 | (color & 0xff00) | color >> 16 & 0xff
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(
            Instant::now() < deadline,
            "not in time: {what}; shown: {:?}",
            shown()
                .iter()
                .map(|(title, at)| format!("{title} {at:?} #{:06x}", color(at)))
                .collect::<Vec<_>>()
        );
        thread::sleep(Duration::from_millis(50));
    }
}

fn only(name: &str) -> bool {
    let shown = shown();
    shown.len() == 1 && shown[0].0.contains(name)
}

fn painted() -> bool {
    only("Live") && color(&shown()[0].1) == GOOD
}

fn stop_renderers(data: &Path) -> bool {
    let folder = data.file_name().unwrap().to_str().unwrap();
    let script = format!(
        "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | \
         Where-Object {{ $_.CommandLine -like '*{folder}*' -and $_.CommandLine -like '*--type=renderer*' }} | \
         ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force; $_.ProcessId }}"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    !output.stdout.is_empty()
}

/// Runs the core with the theme and has `user` act once its page is there.
fn with_theme(script: &str, user: impl FnOnce(&Path) + Send + 'static) -> Vec<String> {
    // One test at a time: there is one desktop.
    static DESKTOP: Mutex<()> = Mutex::new(());
    let _desktop = DESKTOP.lock().unwrap_or_else(PoisonError::into_inner);
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("theme");
    write_theme(&source, script);
    let paths = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
    let data = tempfile::tempdir().unwrap();
    let adapter = MockAdapter::new("test").with(Capability::new(
        CapabilityId::parse("surface.panel").unwrap(),
        Availability::Supported,
        IntegrationEffect::GlintOwnedUi,
    ));
    let mut runtime = Runtime::new(
        Daemon::new(adapter),
        Shell::new(WindowsHost::start(data.path()).unwrap()),
        RuntimeOptions::with_paths(paths),
    )
    .with_system(glint_windows::system_backend(&PlatformSession::current()).unwrap());
    runtime.start().unwrap();
    assert!(only("Glint Default"), "{:?}", shown());
    runtime
        .perform(ThemeOperation::Import {
            path: source,
            reviewed: None,
            origin: None,
        })
        .unwrap();
    runtime
        .perform(ThemeOperation::Use {
            theme: "dev.example.live".into(),
        })
        .unwrap();
    let recover = runtime.panic_switch();
    let _shortcut = GlobalShortcut::register(RECOVERY_SHORTCUT, move || recover.recover()).unwrap();
    let signal = ShutdownSignal::new();
    let stop = signal.clone();
    let folder = data.path().to_owned();
    let user = thread::spawn(move || {
        struct Stop(ShutdownSignal);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.trigger(ShutdownReason::Requested);
            }
        }
        // Also when an assertion fails.
        let _stop = Stop(stop);
        until("the theme's page is painted", painted);
        user(&folder);
    });
    let (_operations, inbox) = operation_channel();
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    let events: Vec<String> = runtime.events().iter().map(ToString::to_string).collect();
    if let Err(panic) = user.join() {
        println!("{events:#?}");
        std::panic::resume_unwind(panic);
    }
    assert!(report.is_clean());
    assert!(shown().is_empty(), "windows stayed after the core");
    events
}

fn safe_mode(events: &[String]) -> Option<&String> {
    events
        .iter()
        .find(|event| event.starts_with("operation safe-mode"))
}

#[test]
fn the_bridge_refuses_what_the_theme_did_not_declare() {
    // The page is only painted this way when the answer was a refusal.
    let events = with_theme(ASKS, |_| {});
    assert_eq!(safe_mode(&events), None);
}

#[test]
fn a_page_that_keeps_crashing_ends_in_safe_mode() {
    let events = with_theme(ASKS, |data| {
        for crash in 1..=CRASHES {
            until("a page to crash", || stop_renderers(data));
            println!("crash {crash}");
            if crash < CRASHES {
                until("the page is back", || only("Live"));
                // The next kill has to hit the next document.
                thread::sleep(Duration::from_secs(1));
            }
        }
        until("the default theme is back", || only("Glint Default"));
    });
    let crashes = events
        .iter()
        .filter(|event| event.contains("its page stopped"))
        .count();
    println!("{crashes} crashes, then {:?}", safe_mode(&events));
    assert!(
        crashes >= CRASHES && safe_mode(&events).is_some(),
        "{events:#?}"
    );
}

#[test]
fn the_shortcut_brings_the_default_theme_back_while_a_page_hangs() {
    let events = with_theme(HANGS, |_| {
        thread::sleep(Duration::from_secs(3));
        let start = Instant::now();
        support::press(b'R');
        until("the default theme is back", || only("Glint Default"));
        println!("back after {:?}", start.elapsed());
    });
    println!("{:?}", safe_mode(&events));
    assert!(safe_mode(&events).is_some(), "{events:#?}");
}
