//! MAC-002: real AppKit panels with real WKWebView pages, in the login session
//! that runs the tests. AppKit wants the main thread, which a test harness keeps
//! for itself, so this is a program of its own.
//!
//! The same with the real core and the default theme:
//! `apps/daemon/e2e/macos-surfaces.sh`.

#[cfg(target_os = "macos")]
#[path = "../../glint-renderer/tests/support/mod.rs"]
mod themes;
#[cfg(target_os = "macos")]
#[path = "../../glint-renderer/tests/support/webkit_host.rs"]
mod webkit_host;

#[cfg(target_os = "macos")]
fn main() {
    use glint_macos::{
        MacosAdapter, MacosCapabilityFamily, MacosWallpaper, surface_host, with_application,
    };
    use glint_platform::{Availability, PlatformSession};
    use glint_surfaces::{BackendErrorKind, SurfaceBackend};
    use glint_system::wallpaper::WallpaperBackend;

    fn start() -> Box<dyn SurfaceBackend> {
        surface_host(&PlatformSession::current())
            .expect("a macOS session")
            .unwrap()
    }
    fn offered() -> Availability {
        let map = MacosAdapter::new().discover();
        map.availability(MacosCapabilityFamily::OwnedWindows)
            .clone()
    }

    let refused = surface_host(&PlatformSession::current())
        .expect("a macOS session")
        .err()
        .expect("nobody serves AppKit's thread yet");
    assert_eq!(refused.kind, BackendErrorKind::Unsupported);
    println!("without an application there is no host ... ok");

    with_application(|| {
        assert_ne!(offered(), Availability::Experimental);
        let host = webkit_host::it_closes_and_opens_again(start());
        assert_eq!(offered(), Availability::Experimental);
        drop(host);
        assert_ne!(offered(), Availability::Experimental, "it has ended");
        println!("surfaces and pages close and open again ... ok");
        // This is not the main thread, which AppKit wants for it (MAC-003).
        assert!(!MacosWallpaper.displays().unwrap().is_empty());
        println!("the core reaches the wallpaper from its own thread ... ok");
        webkit_host::a_page_stays_in_its_window(start());
        println!("a page stays in its window ... ok");
        // The last host ended with a window open.
        drop(webkit_host::it_closes_and_opens_again(start()));
        println!("so does a whole host ... ok");
    });
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("not run: this is not a Mac");
}
