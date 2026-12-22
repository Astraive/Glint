//! RND-001: only the validated files of one installed package are served.

mod support;

use std::fs;

use glint_renderer::{AssetOrigin, CONTENT_SECURITY_POLICY, OriginError, RefusalReason};
use support::{ENTRY, Home, PAGE, open};

fn header(headers: &[(&'static str, &'static str)], name: &str) -> &'static str {
    headers.iter().find(|(n, _)| *n == name).unwrap().1
}

#[test]
fn valid_assets_are_served_with_their_type_and_the_policy() {
    let home = Home::new();
    let package = home.install(
        "fixture.one",
        &[
            ("dist/panel/main.js", "export const panel = 1;"),
            ("dist/panel/with space.css", "body { margin: 0 }"),
            (
                "assets/icon.svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            ),
            ("assets/data.bin", "x"),
        ],
    );
    let origin = open(&package);
    let page = origin.url(ENTRY).unwrap();
    assert!(page.starts_with(origin.base_url()) && page.ends_with(ENTRY));

    let response = origin.respond("GET", &format!("{page}?theme=1#top"));
    assert_eq!((response.status, response.status_text()), (200, "OK"));
    assert_eq!(response.body, PAGE.as_bytes());
    assert_eq!(response.refusal, None);
    let headers = response.headers();
    assert_eq!(header(&headers, "Content-Type"), "text/html; charset=utf-8");
    assert_eq!(
        header(&headers, "Content-Security-Policy"),
        CONTENT_SECURITY_POLICY
    );
    assert_eq!(header(&headers, "X-Content-Type-Options"), "nosniff");

    for (path, content_type) in [
        ("dist/panel/main.js", "text/javascript; charset=utf-8"),
        ("dist/panel/with space.css", "text/css; charset=utf-8"),
        ("theme/tokens.json", "application/json"),
        ("assets/icon.svg", "image/svg+xml"),
        ("assets/data.bin", "application/octet-stream"),
    ] {
        let url = origin.url(path).unwrap();
        assert!(!url.contains(' '), "{url}");
        let response = origin.respond("GET", &url);
        assert_eq!(
            (response.status, response.content_type),
            (200, content_type),
            "{path}"
        );
        assert_eq!(response.body, fs::read(package.path.join(path)).unwrap());
    }

    let head = origin.respond("HEAD", &page);
    assert_eq!((head.status, head.body.len()), (200, 0));
    assert_eq!(origin.url("dist/panel/missing.js"), None);
}

#[test]
fn traversal_and_odd_paths_find_nothing() {
    let home = Home::new();
    let package = home.install("fixture.one", &[]);
    let origin = open(&package);
    // These exist on disk, right beside the served tree.
    assert!(package.path.join("../source.glint").is_file());
    assert!(package.path.join("../install.record").is_file());

    for path in [
        "",
        "../source.glint",
        "../install.record",
        "dist/../../install.record",
        "dist/../glint.json",
        "%2e%2e/install.record",
        "..%2finstall.record",
        "..%5cinstall.record",
        "..\\install.record",
        "%252e%252e/install.record",
        "./glint.json",
        "/glint.json",
        "//glint.json",
        "dist//panel/index.html",
        "dist/panel/",
        "dist/panel",
        "GLINT.JSON",
        "glint.json.",
        "glint.json%20",
        "glint.json%00",
        "glint.json%00.html",
        "glint.json::$DATA",
        "glint.json%",
        "glint.json%2",
        "glint.json%zz",
        "%c3%a9.html",
        "%ff",
        "C:/Windows/win.ini",
        "/etc/passwd",
        "%2fetc%2fpasswd",
        "CON",
        "missing.html",
    ] {
        let response = origin.respond("GET", &format!("{}{path}", origin.base_url()));
        assert_eq!(response.status, 404, "{path}");
        assert_eq!(response.refusal, Some(RefusalReason::NoSuchAsset), "{path}");
        assert!(response.body.is_empty(), "{path}");
        // Error answers are documents too, so they carry the policy.
        assert_eq!(
            header(&response.headers(), "Content-Security-Policy"),
            CONTENT_SECURITY_POLICY
        );
    }
}

#[test]
fn other_packages_and_other_origins_are_denied() {
    let home = Home::new();
    let first = open(&home.install("fixture.one", &[]));
    let second = open(&home.install("fixture.two", &[("secret.txt", "of the second theme")]));
    assert_ne!(first.base_url(), second.base_url());
    let secret = second.url("secret.txt").unwrap();
    assert_eq!(second.respond("GET", &secret).status, 200);

    let host = first.base_url().trim_end_matches('/').to_owned();
    for (url, reason) in [
        (secret, RefusalReason::OtherPackage),
        (
            format!("{host}.example/glint.json"),
            RefusalReason::OtherPackage,
        ),
        (
            format!("{host}@example/glint.json"),
            RefusalReason::OtherPackage,
        ),
        (format!("{host}:80/glint.json"), RefusalReason::OtherPackage),
        (host.clone(), RefusalReason::OtherPackage),
        ("glint:glint.json".to_owned(), RefusalReason::OtherPackage),
        ("file:///etc/passwd".to_owned(), RefusalReason::LocalFile),
        ("FILE://server/share/x".to_owned(), RefusalReason::LocalFile),
        ("https://example.com/x.js".to_owned(), RefusalReason::Remote),
        ("data:text/html,x".to_owned(), RefusalReason::OtherScheme),
        (String::new(), RefusalReason::OtherScheme),
    ] {
        let response = first.respond("GET", &url);
        assert_eq!(
            (response.status, response.refusal),
            (403, Some(reason)),
            "{url}"
        );
        assert!(response.body.is_empty());
    }
}

#[test]
fn only_reads_are_answered() {
    let home = Home::new();
    let origin = open(&home.install("fixture.one", &[]));
    let page = origin.url(ENTRY).unwrap();
    for method in ["POST", "PUT", "DELETE", "OPTIONS", "get", ""] {
        let response = origin.respond(method, &page);
        assert_eq!(
            (response.status, response.refusal),
            (405, Some(RefusalReason::Method))
        );
    }
}

#[test]
fn a_changed_file_is_never_served() {
    let home = Home::new();
    let package = home.install(
        "fixture.one",
        &[("dist/panel/main.js", "export const a = 1;")],
    );
    let origin = open(&package);
    // What a same-user process could do: lift the seal and edit the store.
    glint_package::unseal_package_dir(package.path.parent().unwrap()).unwrap();
    fs::write(
        package.path.join("dist/panel/main.js"),
        "export const a = 2;",
    )
    .unwrap();
    fs::remove_file(package.path.join("theme/tokens.json")).unwrap();
    fs::write(package.path.join("planted.js"), "planted").unwrap();

    for path in ["dist/panel/main.js", "theme/tokens.json"] {
        let response = origin.respond("GET", &origin.url(path).unwrap());
        assert_eq!(
            (response.status, response.refusal, response.body.len()),
            (500, Some(RefusalReason::DamagedAsset), 0),
            "{path}"
        );
    }
    assert_eq!(
        origin.respond("GET", &origin.url(ENTRY).unwrap()).status,
        200
    );
    let planted = format!("{}planted.js", origin.base_url());
    assert_eq!(origin.respond("GET", &planted).status, 404);
}

#[test]
fn an_archive_that_is_not_the_installed_one_opens_no_origin() {
    let home = Home::new();
    let first = home.install("fixture.one", &[]);
    let second = home.install("fixture.two", &[]);
    assert!(matches!(
        AssetOrigin::open(&first.digest, &second.archive_path, &first.path),
        Err(OriginError::Changed)
    ));
    assert!(matches!(
        AssetOrigin::open(
            &first.digest,
            &first.path.join("nothing.glint"),
            &first.path
        ),
        Err(OriginError::Io(_))
    ));
}
