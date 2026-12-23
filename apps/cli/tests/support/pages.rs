//! An installed theme in a browser that stands in for a surface: it gets the
//! files from the same `AssetOrigin` and with the same policy, over HTTP. Needs a
//! Chrome or Edge.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

use glint_installer::InstalledPackage;
use glint_renderer::AssetOrigin;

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

/// Each page of the installed release shows its texts, and asks for nothing
/// that is not in the package.
pub fn check_pages(package: &InstalledPackage, pages: &[(&str, &[&str])]) {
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
