//! The window's navigation guard (MGR-012): only the app's own origin is
//! shown, and everything else is a typed refusal whose text is the log line.
//! That the window really calls it is checked in the running app by
//! `apps/desktop/e2e/window.mjs`.

use glint_desktop::navigation::{Refused, RefusedAction, check_navigation, is_app_origin};

#[test]
fn only_the_embedded_origin_is_shown() {
    assert!(is_app_origin("http", Some("tauri.localhost"), None));
    assert!(is_app_origin("tauri", Some("localhost"), None));
    for (scheme, host, port, origin) in [
        ("https", Some("example.com"), None, "https://example.com"),
        (
            "http",
            Some("localhost"),
            Some(1420),
            "http://localhost:1420",
        ),
        // The app's name, but not the scheme or port that Tauri answers: these
        // reach whatever listens on this computer.
        (
            "https",
            Some("tauri.localhost"),
            None,
            "https://tauri.localhost",
        ),
        (
            "http",
            Some("tauri.localhost"),
            Some(8080),
            "http://tauri.localhost:8080",
        ),
        (
            "http",
            Some("tauri.localhost.example.com"),
            None,
            "http://tauri.localhost.example.com",
        ),
        // Theme content, in the ways a theme could be addressed.
        ("file", None, None, "file:"),
        (
            "glint-theme",
            Some("dev.example.midnight"),
            None,
            "glint-theme://dev.example.midnight",
        ),
        ("data", None, None, "data:"),
        ("blob", None, None, "blob:"),
        ("javascript", None, None, "javascript:"),
        ("tauri", Some("example.com"), None, "tauri://example.com"),
    ] {
        let refused = check_navigation(scheme, host, port).unwrap_err();
        assert_eq!(refused.action, RefusedAction::Navigation);
        assert_eq!(refused.origin, origin);
        assert_eq!(
            refused.to_string(),
            format!("GLINT_DESKTOP_NAVIGATION_REFUSED: refused a navigation to {origin}")
        );
    }
}

#[test]
fn a_new_window_is_its_own_refusal() {
    let refused = Refused::new(RefusedAction::NewWindow, "https", Some("example.com"), None);
    assert_eq!(
        refused.to_string(),
        "GLINT_DESKTOP_NEW_WINDOW_REFUSED: refused a new window for https://example.com"
    );
}
