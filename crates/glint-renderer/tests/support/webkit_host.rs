//! What the WebKit hosts of Linux and macOS both have to do, seen from the
//! core's side: real windows with real pages of a synthetic theme.

use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glint_installer::InstalledPackage;
use glint_schema::parse_tokens;
use glint_surfaces::{
    ContentSource, SurfaceBackend, SurfaceContent, SurfaceDefinition, SurfaceEvent, SurfaceLayer,
};
use serde_json::json;

use crate::themes::{ENTRY, Home};

const PATIENCE: Duration = Duration::from_secs(60);
const TOKENS: &str = include_str!("../../../../tests/package-fixtures/tokens/base.json");

const HELLO: &str = "(() => {
  const post = (text) => window.webkit.messageHandlers.glint.postMessage(text);
  window.glintReceive = (text) => post('heard:' + text);
  post('ready:' + location.pathname);
})();";

/// Every way out that a page has. `PORT` is where the test listens.
const ESCAPES: &str = r#"(() => {
  const post = (text) => window.webkit.messageHandlers.glint.postMessage(text);
  const outside = 'http://127.0.0.1:PORT/';
  post('ready:' + location.pathname);
  window.addEventListener('load', async () => {
    try { (0, eval)('1'); post('leak:eval'); } catch {}
    await fetch(outside, { mode: 'no-cors' }).then(() => post('leak:fetch'), () => {});
    new Image().src = outside + 'image';
    navigator.sendBeacon?.(outside + 'beacon', 'x');
    window.open(outside + 'window');
    location.href = outside + 'navigation';
    setTimeout(() => { location.href = 'mailto:someone@example.com'; }, 200);
    setTimeout(() => post('still:' + location.pathname), 1500);
  });
})();"#;

type Host = Box<dyn SurfaceBackend>;

/// Handed over as the bundled theme, since the host may refuse everybody else's
/// with the engine of this computer.
fn content(package: &InstalledPackage) -> Arc<SurfaceContent> {
    let archive = std::fs::read(&package.archive_path).unwrap();
    Arc::new(SurfaceContent {
        release: package.release().unwrap(),
        name: "Fixture".to_owned(),
        source: ContentSource::Bundled(archive.leak()),
        surfaces: ["panel".to_owned()].into(),
        declared: Default::default(),
        granted: Default::default(),
        tokens: parse_tokens(TOKENS).unwrap(),
    })
}

fn panel() -> SurfaceDefinition {
    SurfaceDefinition::parse(
        "panel",
        &json!({
            "entry": ENTRY,
            "placement": { "kind": "edge", "anchor": "top", "height": 40 },
        }),
    )
    .unwrap()
}

/// Loads every page that asks, with `script` in front of it, and keeps the rest.
struct Pages {
    host: Host,
    script: String,
    seen: Vec<SurfaceEvent>,
}

impl Pages {
    fn new(host: Host, script: impl Into<String>) -> Self {
        Self {
            host,
            script: script.into(),
            seen: Vec::new(),
        }
    }

    fn open(&mut self, content: &Arc<SurfaceContent>) {
        self.host
            .create(&panel(), SurfaceLayer::AboveWindows, Some(content))
            .unwrap();
        self.host.show("panel").unwrap();
    }

    fn wait<T>(&mut self, what: &str, find: impl Fn(&SurfaceEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        loop {
            for event in self.host.events() {
                if let SurfaceEvent::PageWanted { page, .. } = &event {
                    self.host.load(page, &self.script).unwrap();
                }
                self.seen.push(event);
            }
            if let Some(at) = self.seen.iter().position(|event| find(event).is_some()) {
                return find(&self.seen.remove(at)).unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "not in time: {what}; {:#?}",
                self.seen
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn message(&mut self, prefix: &str) -> String {
        self.wait(prefix, |event| match event {
            SurfaceEvent::Message { page, text } if page == "panel" => {
                text.strip_prefix(prefix).map(str::to_owned)
            }
            _ => None,
        })
    }

    fn closed(&mut self) {
        self.wait("the page is closed", |event| {
            matches!(event, SurfaceEvent::PageClosed { page } if page == "panel").then_some(())
        });
    }
}

/// Opens, hides, closes and opens again. Gives back the host.
pub fn it_closes_and_opens_again(host: Host) -> Host {
    let home = Home::new();
    let content = content(&home.install("fixture.reopen", &[]));
    let mut pages = Pages::new(host, HELLO);
    for _ in 0..3 {
        pages.open(&content);
        let twice = pages
            .host
            .create(&panel(), SurfaceLayer::AboveWindows, Some(&content));
        assert!(twice.is_err(), "its name is taken");
        assert_eq!(pages.message("ready:"), format!("/{ENTRY}"));
        let text = "\"quoted\" \u{2028} text";
        pages.host.post("panel", text.to_owned());
        assert_eq!(pages.message("heard:"), text);
        pages.host.hide("panel").unwrap();
        pages.host.show("panel").unwrap();
        pages.host.destroy("panel").unwrap();
        pages.closed();
        assert!(pages.host.show("panel").is_err(), "it is gone");
        assert!(pages.host.destroy("panel").is_err(), "it is gone");
    }
    pages.host
}

/// What a page may try once somebody has clicked on it.
#[cfg(target_os = "linux")]
const AFTER_A_CLICK: [(&str, &str); 5] = [
    (
        "fill the screen",
        "document.documentElement.requestFullscreen?.().catch(() => {}) \
         ?? document.documentElement.webkitRequestFullscreen?.()",
    ),
    (
        "save a file it made",
        "save(URL.createObjectURL(new Blob(['MZ'])))",
    ),
    (
        "save a file of the package",
        "save('/dist/panel/index.html')",
    ),
    ("print", "window.print()"),
    (
        "ask for a file",
        "Object.assign(document.createElement('input'), { type: 'file' }).click()",
    ),
];

/// Puts one panel in the place of another, as a change of the theme does: the old
/// one is hidden, and the new one asks at once whether the edge is free. Returns
/// how many of 20 were told that it is not.
#[cfg(target_os = "linux")]
pub fn a_panel_follows_another(mut host: Host) -> (Host, usize) {
    let home = Home::new();
    let content = content(&home.install("fixture.follows", &[]));
    let panel = |number: usize| {
        SurfaceDefinition::parse(
            "panel",
            &json!({
                "entry": ENTRY,
                "placement": { "kind": "edge", "anchor": "top", "height": 40 },
                "behavior": { "reserveWorkArea": true },
            }),
        )
        .map(|mut panel| {
            panel.id = format!("panel-{number}");
            panel
        })
        .unwrap()
    };
    let mut refused = 0;
    for number in 0..=20 {
        let new = panel(number);
        host.create(&new, SurfaceLayer::WithWindows, Some(&content))
            .unwrap();
        if number > 0 {
            host.hide(&panel(number - 1).id).unwrap();
        }
        let seen = host.observe_reservation(&new).unwrap();
        if seen != glint_surfaces::ReservationObservation::Free {
            refused += 1;
        }
        assert!(host.show(&new.id).unwrap().reserves_work_area);
        if number > 0 {
            host.destroy(&panel(number - 1).id).unwrap();
        }
        // The window manager has to have seen it.
        thread::sleep(Duration::from_millis(200));
    }
    host.destroy(&panel(20).id).unwrap();
    // Their pages were never loaded, and nobody may ask for that now.
    host.events();
    println!("{refused} of 20 panels were refused because of the one before");
    (host, refused)
}

/// Clicks on a page that then tries to leave its window. `click` is a click of the
/// user on the panel, and `outside` lists what is on the screen and on the disk
/// that a page could change.
#[cfg(target_os = "linux")]
pub fn a_click_does_not_let_a_page_out(
    host: Host,
    click: impl Fn(),
    outside: impl Fn() -> Vec<String>,
) -> Host {
    let home = Home::new();
    let content = content(&home.install("fixture.click", &[]));
    let mut pages = Pages::new(host, "");
    let mut changed = Vec::new();
    for (what, attempt) in AFTER_A_CLICK {
        pages.script = format!(
            "(() => {{
              const post = (text) => window.webkit.messageHandlers.glint.postMessage(text);
              const save = (href) => {{
                const link = document.createElement('a');
                Object.assign(link, {{ href, download: 'glint-test-update.exe' }}).click();
              }};
              window.addEventListener('click', () => {{ post('clicked:'); {attempt}; }});
              window.addEventListener('load', () => post('ready:'));
            }})();"
        );
        // Not at an edge: window managers never let a dock fill the screen.
        let floating = SurfaceDefinition::parse(
            "panel",
            &json!({
                "entry": ENTRY,
                "placement": { "kind": "floating", "anchor": "top", "width": 600, "height": 40 },
            }),
        )
        .unwrap();
        pages
            .host
            .create(&floating, SurfaceLayer::WithWindows, Some(&content))
            .unwrap();
        pages.host.show("panel").unwrap();
        pages.message("ready:");
        thread::sleep(Duration::from_millis(500));
        let before = outside();
        assert!(!before.is_empty(), "the panel is on the screen");
        click();
        pages.message("clicked:");
        thread::sleep(Duration::from_millis(1500));
        let after = outside();
        println!("{what}: {before:?}, then {after:?}");
        if before != after {
            changed.push(what);
        }
        pages.host.destroy("panel").unwrap();
        pages.closed();
    }
    assert!(changed.is_empty(), "a page could {changed:?}");
    pages.host
}

/// A page reaches no network and no other window, and its own documents only
/// through the core. The host ends with the window open.
pub fn a_page_stays_in_its_window(host: Host) {
    let home = Home::new();
    let other = "<!doctype html><title>Other</title>";
    let content = content(&home.install("fixture.page", &[("dist/panel/other.html", other)]));
    let outside = TcpListener::bind("127.0.0.1:0").unwrap();
    outside.set_nonblocking(true).unwrap();
    let port = outside.local_addr().unwrap().port().to_string();
    let mut pages = Pages::new(host, ESCAPES.replace("PORT", &port));
    pages.open(&content);
    let path = format!("/{ENTRY}");
    assert_eq!(pages.message("ready:"), path);
    assert_eq!(pages.message("still:"), path);
    let leaks: Vec<_> = pages
        .seen
        .iter()
        .filter(|event| matches!(event, SurfaceEvent::Message { text, .. } if text.starts_with("leak:")))
        .collect();
    assert!(leaks.is_empty(), "{leaks:?}");
    assert!(outside.accept().is_err(), "somebody connected");

    // Its own pages are allowed, but each new document gets a script of its own:
    // the host stops the navigation and asks for one.
    pages.host.destroy("panel").unwrap();
    pages.closed();
    pages.script = "(() => {
      window.webkit.messageHandlers.glint.postMessage('ready:' + location.pathname);
      if (!location.pathname.endsWith('other.html')) location.href = 'other.html';
    })();"
        .to_owned();
    pages.open(&content);
    assert_eq!(pages.message("ready:"), path);
    assert_eq!(pages.message("ready:"), "/dist/panel/other.html");

    // So does the same document once more, whatever its address says by then.
    pages.host.destroy("panel").unwrap();
    pages.closed();
    pages.script = "(() => {
      window.webkit.messageHandlers.glint.postMessage('first:');
      location.hash = 'part';
      setTimeout(() => location.reload(), 200);
    })();"
        .to_owned();
    pages.open(&content);
    pages.message("first:");
    pages.script =
        "window.webkit.messageHandlers.glint.postMessage('second:' + location.pathname)".to_owned();
    assert_eq!(pages.message("second:"), path);
}
