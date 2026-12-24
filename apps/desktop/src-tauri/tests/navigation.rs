//! The window's navigation guard (MGR-012): only the app's own origin is
//! shown, and everything else is a typed refusal whose text is the log line.
//! That the window really calls it is checked in the running app by
//! `apps/desktop/e2e/window.mjs`.

use glint_desktop::navigation::{
    Refused, RefusedAction, StageMove, check_navigation, check_stage, is_app_origin,
};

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

/// MGR-003: the preview's window shows the preview and nothing else.
#[test]
fn the_preview_window_stays_on_its_stage() {
    let stage = "http://127.0.0.1:4711/0123abcd/";
    let to = |url| check_stage(Some(stage), url);
    assert_eq!(to(stage), StageMove::Stay);
    assert_eq!(
        to("http://127.0.0.1:4711/0123abcd/#embedded"),
        StageMove::Stay
    );
    assert_eq!(to("http://127.0.0.1:4711/0123abcd/leave"), StageMove::Leave);
    for elsewhere in [
        "http://127.0.0.1:4711/",
        "http://127.0.0.1:4712/0123abcd/",
        "http://127.0.0.1:4711/0123abcd/events",
        "http://p0123.localhost:4711/panel.html",
        "http://tauri.localhost/index.html",
        "https://example.com/#http://127.0.0.1:4711/0123abcd/",
        "about:blank",
    ] {
        assert_eq!(to(elsewhere), StageMove::Refused, "{elsewhere}");
        assert_eq!(check_stage(None, elsewhere), StageMove::Refused);
    }
    assert_eq!(check_stage(None, stage), StageMove::Refused);
}
