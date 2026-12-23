//! From an idea to somebody else's computer (CRT-004): create, build, validate
//! and pack a theme, then import and show it where there is no Node.js.
//! `cargo test -p glint-cli --test creator_roundtrip`.
//!
//! The ignored tests need Node.js and `pnpm install` for the creator, and a
//! Chrome or Edge that shows the pages; CI runs them with `-- --ignored` on Linux
//! and Windows. The browser stands in for a surface: it gets the files from the
//! same `AssetOrigin` and with the same policy as a surface would, over HTTP.

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

use glint_installer::{InstalledPackage, Installer};
use glint_renderer::AssetOrigin;
use glint_storage::GlintPaths;
use serde_json::{Value, json};
use support::home::Home;
use support::project::{Project, files};

/// `glint ARGS --json` for somebody who has only Glint: `PATH` leads nowhere.
fn consumer(home: &Home, args: &[&str]) -> Value {
    let nowhere = home.work().join("empty");
    fs::create_dir_all(&nowhere).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_glint"))
        .args(args)
        .arg("--json")
        .env("GLINT_HOME", home.root())
        .env("PATH", &nowhere)
        .current_dir(home.work())
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{args:?}\n{text}");
    serde_json::from_str::<Value>(&text).unwrap()["data"].clone()
}

/// Packs `project`, gives the one file to a consumer and imports it there.
fn hand_over(project: &Project, home: &Home) -> InstalledPackage {
    let file = project.path().join("theme-to-give.glint");
    let packed = project.theme(&["pack", "-o", file.to_str().unwrap()], None, 0);
    assert_eq!(packed["data"]["warnings"], 0);
    let given = home.work().join("given.glint");
    // Two temporary folders can be on two disks.
    fs::copy(&file, &given).unwrap();

    let imported = consumer(home, &["theme", "import", "given.glint"]);
    assert_eq!(imported["package"]["digest"], packed["data"]["sha256"]);
    let mut installed = Installer::open(&GlintPaths::under_root(home.root()).unwrap())
        .unwrap()
        .installed()
        .unwrap();
    assert_eq!(installed.len(), 1);
    let installed = installed.remove(0);
    let id = packed["data"]["package"]["id"].as_str().unwrap();
    consumer(home, &["theme", "use", id]);
    // Nothing that only the creator needs came along.
    for name in files(&installed.path) {
        let first = name.split('/').next().unwrap();
        assert!(
            !["node_modules", "src", "vendor", "package.json"].contains(&first),
            "{name}"
        );
    }
    installed
}

/// Serves an installed release on a local port, as a surface would get it.
fn serve(package: &InstalledPackage) -> (String, Arc<Mutex<Vec<String>>>) {
    let origin =
        Arc::new(AssetOrigin::open(&package.digest, &package.archive_path, &package.path).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&log);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (origin, seen) = (Arc::clone(&origin), Arc::clone(&seen));
            thread::spawn(move || answer(&stream, &origin, &seen));
        }
    });
    (url, log)
}

fn answer(mut stream: &TcpStream, origin: &AssetOrigin, seen: &Mutex<Vec<String>>) {
    let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
    // A browser also opens connections that it does not use.
    let Some(request) = lines.next() else { return };
    lines.take_while(|line| !line.is_empty()).for_each(drop);
    let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
    let url = origin
        .url(path.trim_start_matches('/'))
        .unwrap_or_else(|| format!("{}missing", origin.base_url()));
    let response = origin.respond("GET", &url);
    seen.lock()
        .unwrap()
        .push(format!("{} {path}", response.status));
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        response.status_text()
    );
    for (name, value) in response.headers() {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        response.body.len()
    ));
    // The browser may have gone; the page then says so.
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
}

fn browser() -> PathBuf {
    std::env::var_os("CHROME_BIN")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            [
                "/usr/bin/google-chrome",
                "/usr/bin/chromium",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            ]
            .map(PathBuf::from),
        )
        .find(|path| path.is_file())
        .expect("a Chrome or Edge; name one in CHROME_BIN")
}

/// The elements of the page after its scripts ran.
fn shown(url: &str) -> String {
    let profile = tempfile::tempdir().unwrap();
    let output = Command::new(browser())
        .args([
            "--headless=new",
            // Hosted runners have no user namespace for the browser's own sandbox.
            "--no-sandbox",
            "--no-first-run",
            "--disable-extensions",
            "--disable-background-networking",
            "--virtual-time-budget=10000",
            "--dump-dom",
        ])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg(url)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn check_pages(package: &InstalledPackage, pages: &[(&str, &[&str])]) {
    let (url, log) = serve(package);
    for (page, texts) in pages {
        let shown = shown(&format!("{url}/{page}"));
        for text in *texts {
            assert!(
                shown.contains(text),
                "{page} does not show {text}:\n{shown}"
            );
        }
    }
    let refused: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .filter(|line| !line.starts_with("200") && !line.ends_with("favicon.ico"))
        .cloned()
        .collect();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
#[ignore = "needs Node.js, pnpm install and a browser"]
fn a_react_theme_reaches_somebody_without_node() {
    let creator = Project::with_packages("night-owl", "react-basic");
    creator.theme(&["build"], None, 0);
    creator.theme(&["validate", "--strict"], None, 0);
    let home = Home::new();
    let installed = hand_over(&creator, &home);
    // What the pages show comes from React, which runs only if every script was
    // in the package and the policy allows it. No Glint answers in this browser,
    // and the theme says so instead of showing something made up.
    check_pages(
        &installed,
        &[
            (
                "dist/panel/index.html",
                &[
                    "aria-label=\"Panel\"",
                    "No workspaces here",
                    ">Search</button>",
                ],
            ),
            (
                "dist/launcher/index.html",
                &["aria-label=\"Search\"", "Hide or show the panel"],
            ),
        ],
    );
}

#[test]
#[ignore = "needs a browser"]
fn a_declarative_theme_reaches_somebody_without_node() {
    let creator = Project::new("plain", "declarative");
    let home = Home::new();
    let installed = hand_over(&creator, &home);
    check_pages(
        &installed,
        &[("surfaces/panel.html", &["Plain", "Made with Glint"])],
    );
}

#[test]
fn a_package_is_the_same_each_time_and_only_a_good_theme_gets_one() {
    let project = Project::new("plain", "declarative");
    let first = project.theme(&["pack"], None, 0)["data"].clone();
    assert_eq!(first["path"], "plain.glint");
    assert_eq!(
        first["package"],
        json!({ "id": "local.plain", "version": "0.1.0" })
    );
    // The package of last time does not go into the next one.
    let second = project.theme(&["pack"], None, 0)["data"].clone();
    assert_eq!(second["sha256"], first["sha256"]);
    let checked = project.theme(&["validate", "plain.glint"], None, 0);
    assert_eq!(checked["data"]["archive"]["sha256"], first["sha256"]);

    project.theme(&["pack", "-o", "theme.zip"], None, 2);

    let page = project.read("surfaces/panel.html");
    project.write(
        "surfaces/panel.html",
        &page.replace("</body>", "<script>1</script></body>"),
    );
    let refused = &project.theme(&["pack", "-o", "bad.glint"], None, 4)["error"];
    assert_eq!(refused["code"], "GLINT_LINT_INLINE_SCRIPT");
    assert!(!Path::new(&project.path().join("bad.glint")).exists());
}
