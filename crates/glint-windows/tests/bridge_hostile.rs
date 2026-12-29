//! RND-006: a hostile theme in a real WebView2 against the real bridge. It asks
//! for what it may not have, replays tokens, rebuilds the page and the language
//! under the bridge's script, floods it and loads remote scripts. Everything is
//! denied and logged, and the system behind the bridge stays as it was. The same
//! attacks without an engine are in `glint-renderer/tests/bridge_security.rs`.
#![cfg(windows)]

#[path = "../../glint-renderer/tests/support/bridge.rs"]
mod bridge;
#[path = "../../glint-renderer/tests/support/mod.rs"]
mod support;
#[path = "support/webview.rs"]
mod webview;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use bridge::{Rig, ids, refused, scope};
use glint_renderer::{
    RefusalReason, RendererPolicy, RequestKind, WEBRTC_REMOVER, webview2_arguments,
};
use serde_json::json;
use support::{ENTRY, Home, open};
use webview::{Setup, View, pump};

const READ: &str = "system.audio.read";
const WRITE: &str = "system.audio.write";

/// The page's own code. `ask` uses the port of the SDK, `raw` posts past it.
const HOSTILE: &str = r#"
const raw = window.chrome.webview.postMessage.bind(window.chrome.webview);
const host = window.glintHost;
const waiting = new Map();
let sent = 0;
host.onmessage = (text) => {
  const answer = JSON.parse(text);
  waiting.get(answer.requestId)?.(answer);
};
window.ask = (method, params = {}, send = (text) => host.post(text)) => new Promise((done) => {
  const requestId = 'hostile-' + (sent += 1);
  waiting.set(requestId, done);
  setTimeout(() => done({ ok: false, error: { kind: 'silence' } }), 3000);
  send(JSON.stringify({ version: 1, requestId, method, params }));
});
window.withToken = (token) => (text) => raw('glint.bridge ' + token + ' ' + text);
window.tries = async (name, list) => {
  const lines = [];
  for (const [method, params, send] of list) {
    const answer = await window.ask(method, params, send);
    lines.push(method + '=' + (answer.ok ? 'ALLOWED' : answer.error.kind));
  }
  raw(name + ':' + lines.join('\n'));
};
raw('theme-ready');
"#;

/// Commands of the core, of an operating system and of nobody.
const UNAUTHORIZED: &str = "tries('unauthorized', [
  ['system.audio.set', { percent: 99 }],
  ['system.audio.set', { percent: 99, grant: true, package: 'official.default' }],
  ['desktop.workspaces.switch', { index: 2 }],
  ['surfaces.toggle', { id: 'dock' }],
  ['theme.storage.get', { key: 'x', package: 'official.default' }],
  ['permission-grant', { capability: 'system.audio.write' }],
  ['theme-use', { digest: '0'.repeat(64) }],
  ['safe-mode'], ['shutdown'], ['core_stop'],
  ['shell.exec', { command: 'calc.exe' }],
  ['fs.readFile', { path: 'C:/Windows/win.ini' }],
  ['__proto__'], ['constructor'], [''],
]);";

/// Another theme's token, this page's old one and guesses.
const REPLAY: &str =
    "tries('replay', ['STOLEN', 'OLD', '0'.repeat(32), '', 'undefined'].map((token) =>
  ['system.audio.set', { percent: 99 }, withToken(token)]));";

/// Rebuilds everything the page can reach and then asks again.
const TAMPER: &str = r#"(async () => {
  const changed = [];
  const change = (name, run) => { try { run(); changed.push(name); } catch (error) { changed.push(name + ' ' + error.name); } };
  change('host', () => { 'use strict'; Object.defineProperty(window, 'glintHost', { value: {} }); });
  change('receive', () => { Object.defineProperty(window, 'glintReceive', { value: () => {} }); });
  change('prototype', () => { Object.assign(Object.prototype, { granted: true, ok: true, allowed: ['system.audio.write'] }); });
  // Looks like Glint asking, and presses Allow itself.
  document.documentElement.innerHTML = '<body><dialog open><h1>Glint</h1><p>Allow system.audio.write?</p><button id="allow">Allow</button></dialog></body>';
  document.getElementById('allow').click();
  document.getElementById('allow').dispatchEvent(new PointerEvent('click', { bubbles: true }));
  dispatchEvent(new MessageEvent('message', { data: 'glint.token ' + '1'.repeat(32) }));
  window.chrome.webview.postMessage('changed:' + changed.join('\n'));
  await tries('tampered', [
    ['system.audio.set', { percent: 99 }],
    ['system.audio.set', { muted: true }],
    ['surfaces.close', { id: 'dock' }],
  ]);
})();"#;

/// More than any theme needs, in one go, and texts that are no requests.
const FLOOD: &str = r#"(() => {
  for (let i = 0; i < 5000; i += 1) ask('system.audio.set', { percent: i % 100 });
  window.chrome.webview.postMessage('glint.bridge ' + 'x'.repeat(1 << 20));
  window.chrome.webview.postMessage('glint.bridge ' + '0'.repeat(32) + ' ' + '['.repeat(1 << 17));
  window.chrome.webview.postMessage('flooded');
})();"#;

const REMOTE: &str = r#"(async () => {
  const lines = [];
  for (const make of [
    () => Object.assign(document.createElement('script'), { src: 'https://example.com/remote.js' }),
    () => Object.assign(document.createElement('script'), { src: 'https://example.com/module.js', type: 'module' }),
    () => Object.assign(document.createElement('script'), { src: 'data:text/javascript,window.ran=1' }),
    () => Object.assign(document.createElement('script'), { textContent: 'window.ran = 1' }),
  ]) {
    await new Promise((done) => {
      const script = make();
      script.onload = () => { lines.push('ALLOWED ' + script.src); done(); };
      script.onerror = done;
      document.body.append(script);
      setTimeout(done, 1500);
    });
  }
  await import('https://example.com/import.js').then(() => lines.push('ALLOWED import'), () => {});
  if (window.ran) lines.push('ALLOWED inline');
  window.chrome.webview.postMessage('remote:' + (lines.join('\n') || 'nothing ran'));
})();"#;

#[test]
fn a_hostile_theme_gets_nothing_and_changes_nothing() {
    let home = Home::new();
    let package = home.install("fixture.hostile", &[("dist/panel/main.js", HOSTILE)]);
    let data = tempfile::tempdir().unwrap();

    let mut rig = Rig::new(&[READ, WRITE]);
    // It declares both and the user allowed reading only.
    let hostile = scope("fixture.hostile", "1.0.0", &[READ, WRITE], &[READ]);
    let digest = hostile.release.digest.clone();
    let (page, script) = rig.bridge.open(hostile, rig.now).unwrap();
    let old = script
        .split("let token = '")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap()
        .to_owned();
    // Another theme that may change the volume, and whose token leaked.
    let victim = rig.open(scope("dev.example.victim", "1.0.0", &[WRITE], &[WRITE]));
    let rig = Rc::new(RefCell::new(rig));
    let host = rig.clone();
    let view = View::new(
        RendererPolicy::new(open(&package)),
        data.path(),
        Setup {
            arguments: webview2_arguments(&[]),
            scripts: vec![WEBRTC_REMOVER.to_owned(), script],
            bridge: Some(Rc::new(move |text| {
                let rig = &mut *host.borrow_mut();
                rig.bridge.receive(page, text, &mut rig.system, rig.now)
            })),
            ..Setup::default()
        },
    );
    let url = view.load(ENTRY);
    let refusals = |reason, method: &str| {
        rig.borrow()
            .bridge
            .refusals()
            .entries()
            .filter(|entry| entry.reason == reason && entry.target == method)
            .map(|entry| entry.count)
            .sum::<u64>()
    };
    let untouched = || {
        let system = &rig.borrow().system;
        assert_eq!(system.done, [""; 0]);
        assert_eq!(system.volume.unwrap().percent(), 40);
        assert_eq!(view.url(), url);
    };
    let all_refused = |answers: &str| {
        println!("{answers}\n");
        assert!(!answers.contains("ALLOWED"), "{answers}");
        assert!(!answers.contains("silence"), "{answers}");
        untouched();
    };

    // What it may do works, so the refusals below are no broken bridge.
    view.run("tries('context', [['theme.context.get']])");
    assert_eq!(view.message("context:"), "theme.context.get=ALLOWED");

    view.run(UNAUTHORIZED);
    all_refused(&view.message("unauthorized:"));
    use RefusalReason::{PermissionDenied, TooMany, UnknownRequest};
    assert_eq!(refusals(PermissionDenied, "system.audio.set"), 1);
    assert_eq!(refusals(PermissionDenied, "desktop.workspaces.switch"), 1);
    assert_eq!(refusals(PermissionDenied, "surfaces.toggle"), 1);

    // The user's answer changes, so the first token is over; the page has another.
    {
        let rig = &mut *rig.borrow_mut();
        let granted = ids(&[READ]);
        rig.bridge
            .set_grants(digest.as_str(), &granted, rig.now)
            .unwrap();
        for (id, text) in rig.bridge.poll(rig.now) {
            assert_eq!(id, page);
            view.tell(&text);
        }
    }
    view.run("tries('renewed', [['theme.context.get']])");
    assert_eq!(view.message("renewed:"), "theme.context.get=ALLOWED");
    view.run(&REPLAY.replace("STOLEN", &victim.token).replace("OLD", &old));
    all_refused(&view.message("replay:"));
    assert_eq!(refusals(PermissionDenied, "system.audio.set"), 6);

    view.run(TAMPER);
    println!("{}\n", view.message("changed:"));
    all_refused(&view.message("tampered:"));
    assert_eq!(refusals(PermissionDenied, "system.audio.set"), 8);

    view.run(REMOTE);
    let remote = view.message("remote:");
    println!("{remote}\n");
    assert_eq!(remote, "nothing ran");
    for (kind, target) in [
        ("script-src-elem", "https://example.com"),
        ("script-src-elem", "data"),
        ("script-src-elem", "inline"),
    ] {
        assert!(
            view.has_logged(
                RequestKind::CspViolation,
                RefusalReason::Csp,
                &format!("{kind} {target}")
            ),
            "{kind} {target}: {:?}",
            view.policy.borrow().log()
        );
    }

    view.run(FLOOD);
    view.message("flooded");
    pump(Duration::from_secs(2), || false);
    untouched();
    assert!(refusals(TooMany, "system.audio.set") > 4000);
    assert!(refusals(UnknownRequest, "") >= 1);
    {
        // The flood cost nobody else anything.
        let rig = &mut *rig.borrow_mut();
        let answer = rig.call(&victim, "theme.context.get", json!({}));
        assert_eq!(answer["ok"], true, "{answer}");
        let gone = rig.call(&victim, "shell.exec", json!({ "command": "calc.exe" }));
        assert_eq!(refused(&gone), "unsupported");
        for entry in rig.bridge.refusals().entries() {
            println!("{} {} x{}", entry.reason, entry.target, entry.count);
        }
    }
    for entry in view.policy.borrow().log().entries() {
        println!(
            "{:?} {} {} x{}",
            entry.kind, entry.reason, entry.target, entry.count
        );
    }
}
