//! A11Y-004 on the real session: what Windows says about the user's accessibility
//! settings, and that a page in a real WebView2 follows them whatever its theme
//! says. Each setting is put back.
#![cfg(windows)]

#[path = "../../glint-renderer/tests/support/bridge.rs"]
mod bridge;
#[path = "support/mod.rs"]
mod machine;
#[path = "../../glint-renderer/tests/support/mod.rs"]
mod support;
#[path = "support/webview.rs"]
mod webview;

use std::sync::{Mutex, MutexGuard, PoisonError};

use bridge::{Rig, scope};
use glint_platform::{Accessibility, CapabilityAdapter, CapabilitySnapshot};
use glint_renderer::RendererPolicy;
use glint_windows::WindowsAdapter;
use machine::powershell;
use support::{ENTRY, Home, open};
use webview::{Setup, View};
use windows::Win32::UI::Accessibility::{
    HCF_AVAILABLE, HCF_HIGHCONTRASTON, HCF_OPTION_NOTHEMECHANGE, HIGHCONTRASTW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SPI_SETCLIENTAREAANIMATION, SPI_SETHIGHCONTRAST,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

const QUIETLY: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);

/// There is one session.
fn session() -> MutexGuard<'static, ()> {
    static SESSION: Mutex<()> = Mutex::new(());
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

fn animate(on: bool) {
    // SAFETY: this action takes the value itself in place of a pointer.
    unsafe {
        SystemParametersInfoW(
            SPI_SETCLIENTAREAANIMATION,
            0,
            Some(usize::from(on) as *mut core::ffi::c_void),
            QUIETLY,
        )
    }
    .unwrap();
}

/// Runs `change` on the contrast setting and returns the one before.
fn contrast(change: impl FnOnce(&mut HIGHCONTRASTW)) -> HIGHCONTRASTW {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut now = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: a structure with its size, which these actions read or write.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut now).cast()),
            QUIETLY,
        )
        .unwrap();
        let mut next = now;
        change(&mut next);
        SystemParametersInfoW(
            SPI_SETHIGHCONTRAST,
            size,
            Some((&raw mut next).cast()),
            QUIETLY,
        )
        .unwrap();
    }
    now
}

/// The size of text as the Settings app stores it; `None` is as if never changed.
struct TextSize(String);

impl TextSize {
    const KEY: &'static str = "HKCU:\\Software\\Microsoft\\Accessibility";

    fn set(percent: u32) -> Self {
        let key = Self::KEY;
        let before = powershell(&format!(
            "(Get-ItemProperty '{key}' -ErrorAction SilentlyContinue).TextScaleFactor"
        ));
        powershell(&format!(
            "New-Item '{key}' -Force -ErrorAction SilentlyContinue | Out-Null; \
             Set-ItemProperty '{key}' TextScaleFactor {percent} -Type DWord"
        ));
        Self(before)
    }
}

impl Drop for TextSize {
    fn drop(&mut self) {
        let key = Self::KEY;
        powershell(&match self.0.as_str() {
            "" => format!("Remove-ItemProperty '{key}' TextScaleFactor"),
            before => format!("Set-ItemProperty '{key}' TextScaleFactor {before} -Type DWord"),
        });
    }
}

#[test]
fn the_adapter_reads_what_the_user_set() {
    let _session = session();
    let adapter = WindowsAdapter::new();
    let before = adapter.accessibility();
    println!("{before:?}");

    animate(before.reduced_motion);
    assert_eq!(
        adapter.accessibility().reduced_motion,
        !before.reduced_motion
    );
    animate(!before.reduced_motion);

    let on = HCF_HIGHCONTRASTON | HCF_AVAILABLE | HCF_OPTION_NOTHEMECHANGE;
    let mut old = contrast(|setting| setting.dwFlags = on);
    let high = adapter.accessibility().more_contrast;
    old.dwFlags |= HCF_OPTION_NOTHEMECHANGE;
    contrast(|setting| *setting = old);
    assert!(high);

    let size = TextSize::set(150);
    assert_eq!(adapter.accessibility().text_percent, 150);
    drop(size);
    assert_eq!(adapter.accessibility(), before);
}

/// A theme that says the opposite of every setting, also with rules that are
/// `!important` and more exact than those of the settings.
const STUBBORN: &str = ":root:root { --glint-motion-duration-fast: 900ms !important; \
     --glint-font-size-base: 10px !important; --glint-text-secondary: #555555 !important; }
body { color: var(--glint-text-secondary); font-size: var(--glint-font-size-base);
  animation: turn 2s linear infinite !important; }
@keyframes turn { to { rotate: 1turn; } }";

const LOOK: &str = "
const post = window.chrome.webview.postMessage.bind(window.chrome.webview);
window.look = (name) => {
  const root = getComputedStyle(document.documentElement);
  const body = getComputedStyle(document.body);
  post(name + ':' + [
    root.getPropertyValue('--glint-motion-duration-fast').trim(),
    body.animationDuration, body.fontSize, body.color, devicePixelRatio, innerWidth,
  ].join(' | '));
};
const link = Object.assign(document.createElement('link'), { rel: 'stylesheet', href: '/assets/theme.css' });
link.onload = () => post('theme-ready');
document.head.append(link);";

#[test]
fn a_page_follows_the_settings_and_not_its_theme() {
    let _session = session();
    let home = Home::new();
    let files = [("dist/panel/main.js", LOOK), ("assets/theme.css", STUBBORN)];
    let package = home.install("fixture.stubborn", &files);
    let look = |needs: Accessibility, name: &str| {
        let data = tempfile::tempdir().unwrap();
        let mut rig = Rig::new(&[]);
        let settings = |needs| CapabilitySnapshot::empty("fixture").with_accessibility(needs);
        rig.bridge.set_capabilities(settings(needs));
        let mut scope = scope("fixture.stubborn", "1.0.0", &[], &[]);
        scope.context.reduced_motion = false;
        let (_, script) = rig.bridge.open(scope, rig.now).unwrap();
        let view = View::new(
            RendererPolicy::new(open(&package)),
            data.path(),
            Setup {
                scripts: vec![script],
                ..Setup::default()
            },
        );
        view.load(ENTRY);
        view.run(&format!("look('{name}')"));
        let seen = view.message(&format!("{name}:"));
        println!("{name}: {seen}");
        // The user changes a setting while the page is open.
        rig.bridge
            .set_capabilities(settings(Accessibility::default()));
        for (_, text) in rig.bridge.poll(rig.now) {
            view.tell(&text);
        }
        view.run(&format!("setTimeout(() => look('{name} later'), 300)"));
        let later = view.message(&format!("{name} later:"));
        println!("{name}, switched off again: {later}");
        (seen, later)
    };
    let as_the_theme_says = "900ms | 2s | 10px | rgb(85, 85, 85) | 1 | 400";
    let (seen, _) = look(Accessibility::default(), "no setting");
    assert_eq!(seen, as_the_theme_says);
    let every = Accessibility {
        reduced_motion: true,
        more_contrast: true,
        text_percent: 150,
        engine_zooms: false,
    };
    let (seen, later) = look(every, "every setting");
    let own = &bridge::scope("fixture.stubborn", "1.0.0", &[], &[]).tokens;
    let size: f64 = own
        .value(own.default_scheme(), "font.size.base")
        .and_then(|size| size.strip_suffix("px"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        seen,
        format!(
            "0ms | 1e-05s | {}px | rgb(204, 204, 204) | 1 | 400",
            size * 1.5
        )
    );
    assert_eq!(later, as_the_theme_says);

    // Windows' own size of text makes the page larger as a whole, so the tokens stay.
    let _size = TextSize::set(150);
    let needs = Accessibility {
        text_percent: 150,
        engine_zooms: true,
        ..Accessibility::default()
    };
    let (seen, _) = look(needs, "larger text in Windows");
    assert_eq!(seen, "900ms | 2s | 10px | rgb(85, 85, 85) | 1.5 | 267");
}
