//! RND-007: a preview shows a theme from its verified files with made-up data,
//! refuses native actions and has no way to change this computer.
//! `apps/cli/tests/browser/preview.mjs` looks at the same in a real browser.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use glint_installer::Installer;
use glint_preview::{CapabilityFixture, PlatformProfile, ThemeRuntime};
use glint_sources::{LocalSource, PackageSource, ThemeSource};
use glint_storage::GlintPaths;
use serde_json::json;
use support::{Stage, load, request, write_theme};

fn everything_works() -> CapabilityFixture {
    CapabilityFixture {
        platform: PlatformProfile::find("linux:hyprland").unwrap(),
        ..CapabilityFixture::default()
    }
}

type Files = BTreeMap<PathBuf, (u64, std::time::SystemTime)>;

/// Every file below `folder`, with its size and time.
fn contents(folder: &Path) -> Files {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            // Not the entry's own, which Windows updates late for an open file.
            let data = fs::metadata(entry.path()).unwrap();
            if data.is_dir() {
                folders.push(entry.path());
            } else {
                found.insert(entry.path(), (data.len(), data.modified().unwrap()));
            }
        }
    }
    found
}

#[test]
fn a_theme_shows_made_up_data_and_every_native_action_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    write_theme(&tmp.path().join("theme"), "1.0.0", &["panel", "launcher"]);
    let theme = load(&tmp.path().join("theme"), tmp.path());
    let mut stage = Stage::open(vec![theme], everything_works());
    let panel = stage.frame("panel");
    let token = stage.load(&panel);

    let topics = json!({ "topics": ["audio", "workspaces"] });
    let read = stage.call(&panel, &token, "events.snapshot", topics.clone());
    let values = json!([
        { "topic": "audio", "percent": 30, "muted": false },
        { "topic": "workspaces", "active": 1, "count": 3 },
    ]);
    assert_eq!(read["value"]["values"], values);
    let context = stage.call(&panel, &token, "theme.context.get", json!({}));
    assert_eq!(context["value"]["platform"], "linux");
    assert_eq!(
        context["value"]["reducedMotion"], true,
        "as the person's browser says"
    );

    for (method, params) in [
        ("system.audio.set", json!({ "percent": 90 })),
        ("desktop.workspaces.switch", json!({ "index": 2 })),
        ("system.brightness.set", json!({ "percent": 90 })),
        ("system.power.sleep", json!({})),
        ("system.power.shutdown", json!({ "restart": true })),
    ] {
        let answer = stage.call(&panel, &token, method, params);
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"]["kind"], "permission-denied", "{method}");
    }
    for method in ["shell.exec", "fs.write", "http.get"] {
        let answer = stage.call(&panel, &token, method, json!({}));
        assert_eq!(answer["error"]["kind"], "unsupported", "{method}");
    }
    let after = stage.call(&panel, &token, "events.snapshot", topics.clone());
    assert_eq!(after["value"]["values"], values, "nothing changed");
    let refused = stage.state()["refused"].clone();
    for what in [
        "system.audio.set",
        "desktop.workspaces.switch",
        "shell.exec",
    ] {
        assert!(
            refused
                .as_array()
                .unwrap()
                .iter()
                .any(|line| line["what"] == what),
            "{what} is not shown: {refused}"
        );
    }

    // A surface of the theme is Glint's own window, so it opens.
    assert_eq!(stage.frame("launcher")["shown"], false);
    let opened = stage.call(
        &panel,
        &token,
        "surfaces.toggle",
        json!({ "id": "launcher" }),
    );
    assert_eq!(opened["ok"], true);
    assert_eq!(stage.frame("launcher")["shown"], true);

    // Somebody who asks for it can try a control. Only the simulation changes.
    assert_eq!(stage.post("simulate", json!(true)).status, 200);
    let answer = stage.call(&panel, &token, "system.audio.set", json!({ "percent": 90 }));
    assert_eq!(answer["value"]["percent"], 90);
    let after = stage.call(&panel, &token, "events.snapshot", topics);
    assert_eq!(after["value"]["values"][0]["percent"], 90);
}

#[test]
fn a_preview_of_an_installed_theme_leaves_glints_own_files_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(tmp.path().join("home")).unwrap();
    write_theme(&tmp.path().join("theme"), "1.0.0", &["panel"]);
    let digest = {
        let mut installer = Installer::open(&paths).unwrap();
        let source = ThemeSource::LocalDirectory {
            path: tmp.path().join("theme"),
        };
        let staged = LocalSource::new()
            .stage(&source, &installer.staging_root())
            .unwrap();
        installer
            .install(staged.candidate, staged.origin)
            .unwrap()
            .digest
    };
    let runtime = ThemeRuntime::new(paths.clone());
    // The installer is open elsewhere, as in a running core.
    let running = Installer::open(&paths).unwrap();
    let before = contents(&tmp.path().join("home"));
    assert!(
        before
            .keys()
            .any(|path| path.starts_with(paths.store_dir()))
    );
    let preview = runtime
        .preview(&[(&digest, "local")], None, everything_works())
        .unwrap();
    assert_eq!(preview.state()["desktops"][0]["title"], "Fixture 1.0.0");
    drop(preview);

    // An update beside it, before it is installed (MGR-006).
    write_theme(&tmp.path().join("newer"), "1.1.0", &["panel"]);
    let private = tempfile::tempdir().unwrap();
    let staged = LocalSource::new()
        .stage(
            &ThemeSource::LocalDirectory {
                path: tmp.path().join("newer"),
            },
            private.path(),
        )
        .unwrap();
    let preview = runtime
        .preview(&[(&digest, "local")], Some(staged), everything_works())
        .unwrap();
    let state = preview.state();
    assert_eq!(state["desktops"][0]["title"], "Fixture 1.0.0");
    assert_eq!(state["desktops"][1]["title"], "Fixture 1.1.0");
    drop(preview);
    // The packages, the database and everything else, by name, size and time.
    assert_eq!(contents(&tmp.path().join("home")), before);
    drop(running);

    // Not a digest, not installed, or not what was installed.
    let unknown = "0".repeat(64);
    for wrong in ["../../etc", unknown.as_str()] {
        assert!(
            runtime
                .preview(&[(wrong, "local")], None, everything_works())
                .is_err()
        );
    }
    support::remove_packages(paths.data_dir());
}

#[test]
fn the_address_answers_only_its_own_pages() {
    let tmp = tempfile::tempdir().unwrap();
    write_theme(&tmp.path().join("theme"), "1.0.0", &["panel"]);
    let theme = load(&tmp.path().join("theme"), tmp.path());
    let stage = Stage::open(vec![theme], everything_works());
    let (port, key) = (stage.port, stage.key.clone());
    let own = format!("127.0.0.1:{port}");
    let get = |host: &str, path: &str| request(port, "GET", path, &[("Host", host)], "");

    let page = get(&own, &format!("/{key}/"));
    assert_eq!(page.status, 200);
    let policy = page.header("Content-Security-Policy");
    assert!(policy.starts_with("default-src 'none'"));
    assert!(policy.contains(&format!("frame-src http://*.localhost:{port};")));
    assert_eq!(page.header("Access-Control-Allow-Origin"), "");
    // A name that somebody pointed at this computer, and a guessed address.
    assert_eq!(
        get(&format!("evil.example:{port}"), &format!("/{key}/")).status,
        403
    );
    assert_eq!(get("127.0.0.1", &format!("/{key}/")).status, 403);
    assert_eq!(get(&own, "/").status, 404);
    assert_eq!(get(&own, &format!("/{}/state", "0".repeat(32))).status, 404);

    // Another page of this browser cannot steer it, not even the theme's.
    let theme = stage.frame("panel")["url"].as_str().unwrap().to_owned();
    let theme = theme[..theme[7..].find('/').unwrap() + 7].to_owned();
    for origin in ["", "null", "https://evil.example", theme.as_str()] {
        let headers = [("Host", own.as_str()), ("Origin", origin)];
        let path = format!("/{key}/simulate");
        assert_eq!(request(port, "POST", &path, &headers, "true").status, 403);
    }
    assert_eq!(stage.state()["simulate"], false);
    assert_eq!(stage.post("simulate", json!("yes")).status, 400);
    assert_eq!(stage.post("format-disk", json!(null)).status, 400);

    // The theme's origin has the packaged files and nothing else.
    let file = stage.get(&format!("{theme}/shared.css"));
    assert_eq!(
        (file.status, file.body.as_str()),
        (200, "body { margin: 0 }")
    );
    let policy = file.header("Content-Security-Policy");
    assert!(policy.contains("connect-src 'none'") && policy.contains("frame-src 'none'"));
    let stage_only = format!("frame-ancestors http://127.0.0.1:{port}");
    assert!(policy.split("; ").any(|directive| directive == stage_only));
    assert_eq!(file.header("X-DNS-Prefetch-Control"), "off");
    for missing in ["../glint.json", "%2e%2e/x", "nothing.js", "SHARED.css"] {
        assert_eq!(
            stage.get(&format!("{theme}/{missing}")).status,
            404,
            "{missing}"
        );
    }

    // A page that is not the one of a frame is no page on the bridge, and has no
    // WebRTC either.
    let page = stage.get(&format!("{theme}/panel.html")).body;
    assert!(page.starts_with("<!doctype html><script src=\"/.glint/frame.js\"></script>"));
    for script in ["frame.js", "frame.js?frame=999"] {
        let script = stage.get(&format!("{theme}/.glint/{script}"));
        assert_eq!(script.status, 200);
        assert!(script.body.contains("RTC") && !script.body.contains("token"));
    }
    // Another site cannot end a frame's page by reading its script.
    let panel = stage.frame("panel");
    let script = format!("/.glint/frame.js?frame={}", panel["id"]);
    let host = &theme["http://".len()..];
    for (site, status) in [
        ("cross-site", 403),
        ("same-site", 403),
        ("same-origin", 200),
    ] {
        let headers = [("Host", host), ("Sec-Fetch-Site", site)];
        assert_eq!(request(port, "GET", &script, &headers, "").status, status);
    }
    assert_eq!(
        get(&format!("p0.localhost:{port}"), "/shared.css").status,
        403
    );
}

#[test]
fn the_end_of_a_preview_closes_its_address() {
    let tmp = tempfile::tempdir().unwrap();
    write_theme(&tmp.path().join("theme"), "1.0.0", &["panel"]);
    let theme = load(&tmp.path().join("theme"), tmp.path());
    let stage = Stage::open(vec![theme], CapabilityFixture::default());
    let port = stage.port;
    assert!(stage.preview.is_open() || stage.event("state").is_object());
    drop(stage);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}
