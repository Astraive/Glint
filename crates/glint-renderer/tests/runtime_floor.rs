//! RND-010: which engine versions may run other people's themes.

use glint_renderer::Engine;

#[test]
fn the_floor_itself_and_everything_above_pass() {
    for version in ["157.0.0.0", "157.0.4341.60", "158.0.4370.61", "1000.0.0.0"] {
        assert_eq!(Engine::WebView2.check(version), Ok(()), "{version}");
    }
    for version in ["2.54.3", "2.54.10", "2.56.0", "3.0"] {
        assert_eq!(Engine::WebKitGtk.check(version), Ok(()), "{version}");
    }
    // Insider channels add their name.
    assert_eq!(Engine::WebView2.check("159.0.4400.1 beta"), Ok(()));
}

#[test]
fn an_older_or_unreadable_version_is_refused_with_the_way_out() {
    for version in ["156.0.4314.56", "99.0.1150.0", "", "latest", "-1.0"] {
        let error = Engine::WebView2.check(version).unwrap_err();
        assert_eq!(error.found, version);
        let text = error.to_string();
        assert!(text.contains("157.0.0"), "{text}");
        assert!(text.contains("Windows Update"), "{text}");
        assert!(text.contains("only the default theme"), "{text}");
    }
    assert!(Engine::WebKitGtk.check("2.54.2").is_err());
    assert!(Engine::WebKitGtk.check("2.52.6").is_err());
}
