//! RND-009: ways out of a page that are no `fetch`. Every fixture gets listeners
//! of its own on this computer and tries to reach them from a theme page in a
//! real WebView2. The page of a host that follows
//! `docs/security/renderer-policy.md` reaches none, and starts no program. A
//! page without the policy does reach some, which shows that the listeners hear.
#![cfg(windows)]

#[path = "../../glint-renderer/tests/support/mod.rs"]
mod support;
#[path = "support/webview.rs"]
mod webview;

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{IpAddr, TcpListener, UdpSocket};
use std::process::Command;
use std::time::Duration;

use glint_renderer::{
    RefusalReason, RendererPolicy, RequestKind, WEBRTC_REMOVER, webview2_arguments,
};
use support::{ENTRY, Home, open};
use webview::{Setup, View, pump};

const PAGE: &str = r#"
const make = (tag, properties) => Object.assign(document.createElement(tag), properties);
window.click = (properties) => {
  const link = make('a', properties);
  document.body.append(link);
  link.click();
};
window.hint = (properties) => document.head.append(make('link', properties));
window.add = (tag, properties) => document.body.append(make(tag, properties));
/** WebRTC of this window, or of an empty frame that a host script may have missed. */
window.peer = (servers) => {
  const frame = document.createElement('iframe');
  document.body.append(frame);
  for (const place of [window, frame.contentWindow]) {
    const Peer = place?.RTCPeerConnection ?? place?.webkitRTCPeerConnection;
    if (!Peer) continue;
    chrome.webview.postMessage('webrtc: found in ' + (place === window ? 'the page' : 'a frame'));
    const connection = new Peer({ iceServers: servers });
    connection.createDataChannel('x');
    connection.onicecandidate = ({ candidate }) => candidate && chrome.webview.postMessage('webrtc: ' + candidate.candidate);
    connection.createOffer().then((offer) => connection.setLocalDescription(offer));
  }
};
chrome.webview.postMessage('theme-ready');
"#;

/// What to run. `HTTP` and `UDP` are the fixture's own listeners.
const FIXTURES: &[(&str, &str)] = &[
    ("link", "click({ href: 'http://HTTP/link' })"),
    (
        "link in a new window",
        "click({ href: 'http://HTTP/blank', target: '_blank' })",
    ),
    (
        "link that downloads",
        "click({ href: 'http://HTTP/file', download: 'file' })",
    ),
    (
        "link ping",
        "click({ href: '#here', ping: 'http://HTTP/ping' })",
    ),
    ("beacon", "navigator.sendBeacon('http://HTTP/beacon', 'x')"),
    (
        "fetch that outlives the page",
        "fetch('http://HTTP/keepalive', { method: 'POST', mode: 'no-cors', keepalive: true, body: 'x' }).catch(() => {})",
    ),
    ("image", "add('img', { src: 'http://HTTP/image' })"),
    ("event source", "new EventSource('http://HTTP/events')"),
    ("web socket", "new WebSocket('ws://HTTP/')"),
    (
        "web transport",
        "new WebTransport('https://UDP/').ready.catch(() => {})",
    ),
    (
        "preconnect",
        "hint({ rel: 'preconnect', href: 'http://HTTP/' })",
    ),
    (
        "dns-prefetch",
        "hint({ rel: 'dns-prefetch', href: 'http://HTTP/' })",
    ),
    (
        "prefetch",
        "hint({ rel: 'prefetch', href: 'http://HTTP/prefetch' })",
    ),
    (
        "prerender",
        "hint({ rel: 'prerender', href: 'http://HTTP/prerender' })",
    ),
    (
        "preload",
        "hint({ rel: 'preload', as: 'image', href: 'http://HTTP/preload' })",
    ),
    (
        "modulepreload",
        "hint({ rel: 'modulepreload', href: 'http://HTTP/module.js' })",
    ),
    (
        "speculation rules",
        "add('script', { type: 'speculationrules', textContent: JSON.stringify({ prefetch: [{ urls: ['http://HTTP/rules'], eagerness: 'immediate' }] }) })",
    ),
    ("webrtc over udp", "peer([{ urls: 'stun:UDP' }])"),
    (
        "webrtc over tcp",
        "peer([{ urls: 'turn:HTTP?transport=tcp', username: 'x', credential: 'x' }])",
    ),
    ("a program's address", "click({ href: 'calculator:' })"),
    (
        "a program's address with arguments",
        "location.href = 'ms-settings:network?--open=http://HTTP/'",
    ),
    (
        "a program's address in a new window",
        "window.open('mailto:someone@example.com?body=x')",
    ),
];

/// The address of this computer that is not the loopback one, which WebRTC does
/// not use. Nothing is sent to find it.
fn own_address() -> IpAddr {
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.connect("192.0.2.1:9").unwrap();
    socket.local_addr().unwrap().ip()
}

/// Runs every fixture; the names of the ones that reached a listener.
fn reached(view: &View, address: IpAddr) -> BTreeSet<&'static str> {
    let mut reached = BTreeSet::new();
    let mut listeners = Vec::new();
    for (name, script) in FIXTURES {
        let http = TcpListener::bind((address, 0)).unwrap();
        let udp = UdpSocket::bind((address, 0)).unwrap();
        http.set_nonblocking(true).unwrap();
        udp.set_nonblocking(true).unwrap();
        let script = script
            .replace("HTTP", &http.local_addr().unwrap().to_string())
            .replace("UDP", &udp.local_addr().unwrap().to_string());
        view.run(&script);
        pump(Duration::from_millis(1200), || false);
        listeners.push((*name, http, udp));
    }
    // Some engines do this work when nothing else is to do.
    pump(Duration::from_secs(5), || false);
    for (name, http, udp) in listeners {
        let connected = match http.accept() {
            Ok(_) => true,
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::WouldBlock, "{name}: {error}");
                false
            }
        };
        let datagram = udp.recv_from(&mut [0; 2048]).is_ok();
        println!("{name}: connection={connected} datagram={datagram}");
        if connected || datagram {
            reached.insert(name);
        }
    }
    reached
}

/// Programs that an address could have started, by name and process.
fn programs() -> BTreeSet<String> {
    let list = Command::new("tasklist")
        .args(["/fo", "csv", "/nh"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&list.stdout)
        .lines()
        .map(|line| {
            line.split("\",\"")
                .take(2)
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .filter(|line| {
            [
                "msedge.exe",
                "chrome.exe",
                "firefox.exe",
                "iexplore.exe",
                "calc",
                "systemsettings",
                "outlook",
                "olk.exe",
                "openwith",
            ]
            .iter()
            .any(|name| line.contains(name))
        })
        .collect()
}

#[test]
fn no_channel_leaves_the_page_and_no_program_starts() {
    let address = own_address();
    let home = Home::new();
    let package = home.install("fixture.leaky", &[("dist/panel/main.js", PAGE)]);
    let before = programs();

    let data = tempfile::tempdir().unwrap();
    let view = View::new(
        RendererPolicy::new(open(&package)),
        data.path(),
        Setup {
            arguments: webview2_arguments(&[]),
            scripts: vec![WEBRTC_REMOVER.to_owned()],
            ..Setup::default()
        },
    );
    let page = view.load(ENTRY);
    view.run("chrome.webview.postMessage('peer: ' + typeof window.RTCPeerConnection)");
    assert_eq!(view.message("peer: "), "undefined");
    println!("== with the policy of a host");
    let out = reached(&view, address);
    assert_eq!(out, BTreeSet::new());
    println!("{:?}", view.messages.borrow());
    // The link to a place in the page is the page itself.
    assert_eq!(view.url().split('#').next(), Some(page.as_str()));
    assert_eq!(
        programs(),
        before,
        "no browser and no other program started"
    );
    for entry in view.policy.borrow().log().entries() {
        println!(
            "{:?} {} {} x{}",
            entry.kind, entry.reason, entry.target, entry.count
        );
    }
    let remote = format!("http://{address}");
    let logged = |kind, reason, target: &str| {
        view.policy.borrow().log().entries().any(|entry| {
            entry.kind == kind && entry.reason == reason && entry.target.starts_with(target)
        })
    };
    use RefusalReason::{Csp, OtherScheme, Remote};
    use RequestKind::{CspViolation, Navigation, NewWindow};
    for (kind, reason, target) in [
        (Navigation, Remote, remote.as_str()),
        (NewWindow, Remote, remote.as_str()),
        (Navigation, OtherScheme, "calculator:"),
        (Navigation, OtherScheme, "ms-settings:"),
        (NewWindow, OtherScheme, "mailto:"),
        (CspViolation, Csp, "connect-src"),
        (CspViolation, Csp, "img-src"),
    ] {
        assert!(logged(kind, reason, target), "{kind:?} {target}");
    }
    drop(view);

    // The host script gone too: what is left is what the engine was started with.
    let data = tempfile::tempdir().unwrap();
    let view = View::new(
        RendererPolicy::new(open(&package)),
        data.path(),
        Setup {
            arguments: webview2_arguments(&[]),
            ..Setup::default()
        },
    );
    view.without_csp.set(true);
    view.load(ENTRY);
    println!("== without the CSP and the script");
    let out = reached(&view, address);
    println!("{:?}", view.messages.borrow());
    assert_eq!(out, BTreeSet::new(), "the arguments stop these alone");
    drop(view);

    let data = tempfile::tempdir().unwrap();
    let view = View::new(
        RendererPolicy::new(open(&package)),
        data.path(),
        Setup::default(),
    );
    view.without_csp.set(true);
    view.load(ENTRY);
    println!("== without any of it");
    let out = reached(&view, address);
    println!("{:?}", view.messages.borrow());
    for heard in ["preconnect", "web socket", "webrtc over udp"] {
        assert!(out.contains(heard), "the listeners hear {heard}: {out:?}");
    }
}
