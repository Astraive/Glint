//! RND-002: remote scripts, local files and external navigation are refused
//! and logged. What the engines themselves enforce is tested with a real
//! WebView2 in `glint-windows` and with WebKit in the host spikes.

mod support;

use glint_renderer::{
    CONTENT_SECURITY_POLICY, Refusal, RefusalLog, RefusalReason, RendererPolicy, RequestKind,
    VIOLATION_REPORTER, new_document,
};
use support::{ENTRY, Home, open};

fn policy(home: &Home) -> RendererPolicy {
    RendererPolicy::new(open(&home.install("fixture.one", &[])))
}

fn logged(policy: &RendererPolicy) -> Vec<(RequestKind, RefusalReason, &str, u64)> {
    let row = |r: &'_ Refusal| (r.kind, r.reason, r.count);
    policy
        .log()
        .entries()
        .map(|refusal| {
            let (kind, reason, count) = row(refusal);
            (kind, reason, refusal.target.as_str(), count)
        })
        .collect()
}

#[test]
fn a_reload_leaves_the_fragment_behind() {
    let page = "glint://fixture.one/index.html";
    for (document, url, opened) in [
        (page, "glint://fixture.one/index.html#part", page),
        ("glint://fixture.one/index.html#part", page, page),
        (
            "glint://fixture.one/index.html#part",
            "glint://fixture.one/index.html#part",
            page,
        ),
        // Another document is not on the screen yet.
        (
            page,
            "glint://fixture.one/other.html#part",
            "glint://fixture.one/other.html#part",
        ),
    ] {
        assert_eq!(new_document(document, url), opened, "{document} to {url}");
    }
}

#[test]
fn a_theme_stays_on_its_own_origin() {
    let home = Home::new();
    let mut policy = policy(&home);
    let page = policy.origin().url(ENTRY).unwrap();
    assert_eq!(policy.check(RequestKind::Navigation, &page), Ok(()));
    assert_eq!(
        policy.check(RequestKind::Navigation, &format!("{page}#settings")),
        Ok(())
    );
    assert_eq!(policy.check(RequestKind::Resource, &page), Ok(()));
    assert_eq!(policy.respond("GET", &page).status, 200);
    assert!(logged(&policy).is_empty());

    // Its own pages are fine, but not in a frame, a second window or a file.
    for kind in [
        RequestKind::Frame,
        RequestKind::NewWindow,
        RequestKind::Download,
    ] {
        assert_eq!(
            policy.check(kind, &page),
            Err(RefusalReason::NotAllowedHere)
        );
    }
    assert_eq!(policy.log().entries().count(), 3);
}

#[test]
fn remote_script_file_and_external_navigation_are_refused_and_logged() {
    use RequestKind::{Frame, Navigation, NewWindow, Resource};
    let home = Home::new();
    let mut policy = policy(&home);
    let other = open(&home.install("fixture.two", &[]));
    let other_page = other.url(ENTRY).unwrap();
    let own = policy.origin().base_url().trim_end_matches('/').to_owned();
    let look_alike = format!("{own}.example.com/");

    let attempts: [(RequestKind, &str, RefusalReason, &str); 14] = [
        (
            Resource,
            "https://example.com/remote.js",
            RefusalReason::Remote,
            "https://example.com",
        ),
        (
            Resource,
            "http://example.com/mixed.png",
            RefusalReason::Remote,
            "http://example.com",
        ),
        (
            Resource,
            "wss://example.com/socket",
            RefusalReason::Remote,
            "wss://example.com",
        ),
        (
            Navigation,
            "file:///etc/passwd",
            RefusalReason::LocalFile,
            "file://",
        ),
        (
            Navigation,
            "file://server/share",
            RefusalReason::LocalFile,
            "file://server",
        ),
        (
            Navigation,
            "HTTPS://user:secret@example.com/?q=secret",
            RefusalReason::Remote,
            "HTTPS://example.com",
        ),
        (
            Navigation,
            "javascript:alert(1)",
            RefusalReason::OtherScheme,
            "javascript:",
        ),
        (
            Navigation,
            "data:text/html,secret",
            RefusalReason::OtherScheme,
            "data:",
        ),
        (
            Navigation,
            "about:blank",
            RefusalReason::OtherScheme,
            "about:",
        ),
        (
            Navigation,
            "mailto:someone@example.com",
            RefusalReason::OtherScheme,
            "mailto:",
        ),
        (
            Navigation,
            &other_page,
            RefusalReason::OtherPackage,
            other.base_url().trim_end_matches('/'),
        ),
        (
            Navigation,
            &look_alike,
            RefusalReason::OtherPackage,
            look_alike.trim_end_matches('/'),
        ),
        (
            NewWindow,
            "https://example.com/popup",
            RefusalReason::Remote,
            "https://example.com",
        ),
        (
            Frame,
            "https://example.com/frame",
            RefusalReason::Remote,
            "https://example.com",
        ),
    ];
    for (kind, url, reason, _) in attempts {
        assert_eq!(policy.check(kind, url), Err(reason), "{url}");
    }
    let expected: Vec<_> = attempts
        .iter()
        .map(|(kind, _, reason, target)| (*kind, *reason, *target, 1))
        .collect();
    assert_eq!(logged(&policy), expected);
    // Nothing a theme tried to send away survives in the log.
    assert!(!format!("{:?}", policy.log()).contains("secret"));
}

#[test]
fn refused_asset_requests_are_logged_too() {
    let home = Home::new();
    let mut policy = policy(&home);
    let missing = format!("{}favicon.ico", policy.origin().base_url());
    assert_eq!(policy.respond("GET", &missing).status, 404);
    assert_eq!(
        policy.respond("GET", "https://example.com/x.js").status,
        403
    );
    let reasons: Vec<_> = policy.log().entries().map(|r| (r.kind, r.reason)).collect();
    assert_eq!(
        reasons,
        [
            (RequestKind::Resource, RefusalReason::NoSuchAsset),
            (RequestKind::Resource, RefusalReason::Remote),
        ]
    );
}

#[test]
fn the_log_is_bounded_and_counts_repeats() {
    let home = Home::new();
    let mut policy = policy(&home);
    for _ in 0..1000 {
        let _ = policy.check(RequestKind::Navigation, "https://example.com/");
    }
    assert_eq!(logged(&policy)[0].3, 1000);
    for host in 0..200 {
        let _ = policy.check(RequestKind::Resource, &format!("https://h{host}.example/"));
    }
    assert_eq!(policy.log().entries().count(), RefusalLog::CAPACITY);
    assert_eq!(
        policy.log().forgotten(),
        1000 + 200 - RefusalLog::CAPACITY as u64
    );
    assert_eq!(logged(&policy).last().unwrap().2, "https://h199.example");

    let _ = policy.check(
        RequestKind::Navigation,
        &format!("https://{}/", "a".repeat(10_000)),
    );
    assert!(logged(&policy).last().unwrap().2.len() < 200);
}

#[test]
fn csp_reports_are_logged_without_what_they_carry() {
    let home = Home::new();
    let mut policy = policy(&home);
    for message in [
        "glint.renderer.csp-violation script-src-elem https://example.com/remote.js?token=secret",
        "glint.renderer.csp-violation script-src eval",
        "glint.renderer.csp-violation",
    ] {
        let is_report = message.starts_with("glint.renderer.csp-violation ");
        assert_eq!(policy.observe_message(message), is_report, "{message}");
    }
    assert!(!policy.observe_message("panel-ready"));
    assert_eq!(
        logged(&policy),
        [
            (
                RequestKind::CspViolation,
                RefusalReason::Csp,
                "script-src-elem https://example.com",
                1
            ),
            (
                RequestKind::CspViolation,
                RefusalReason::Csp,
                "script-src eval",
                1
            ),
        ]
    );
    // The page side and the host side agree on the message.
    assert!(VIOLATION_REPORTER.contains("'glint.renderer.csp-violation '"));
}

#[test]
fn the_csp_allows_the_own_origin_and_nothing_that_runs_or_sends() {
    let directives: Vec<(&str, &str)> = CONTENT_SECURITY_POLICY
        .split("; ")
        .map(|directive| directive.split_once(' ').unwrap())
        .collect();
    let of = |name: &str| directives.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    for closed in [
        "default-src",
        "connect-src",
        "frame-src",
        "worker-src",
        "object-src",
        "base-uri",
        "form-action",
        "frame-ancestors",
    ] {
        assert_eq!(of(closed), Some("'none'"), "{closed}");
    }
    for own in ["script-src", "style-src", "font-src", "media-src"] {
        assert_eq!(of(own), Some("'self'"), "{own}");
    }
    assert_eq!(of("img-src"), Some("'self' data:"));
    // No downloads, no dialogs and no printing.
    let sandbox = of("sandbox").unwrap();
    assert!(!sandbox.contains("downloads") && !sandbox.contains("modals"));
    assert!(!CONTENT_SECURITY_POLICY.contains("unsafe") && !CONTENT_SECURITY_POLICY.contains('*'));
}
