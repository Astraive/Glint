//! RND-003: what a hostile page tries on the bridge. Every request is checked
//! again against its page, its token, the manifest, the user's consent and the
//! system. Synthetic themes; the system behind the bridge is in memory.

#[path = "support/bridge.rs"]
mod support;

use std::time::Duration;

use glint_events::{SystemEvent, Volume};
use glint_platform::{Availability, UnavailableKind};
use glint_renderer::bridge::{MAX_SUBSCRIPTIONS, REQUEST_BURST, TOKEN_LIFETIME};
use serde_json::json;
use support::{Rig, ids, refused, scope};

const READ: &str = "system.audio.read";
const WRITE: &str = "system.audio.write";

fn volume(percent: u8) -> serde_json::Value {
    json!({ "percent": percent })
}

#[test]
fn a_token_that_ran_out_is_refused_and_a_renewed_one_works() {
    let mut rig = Rig::new(&[WRITE]);
    let page = rig.open(scope("dev.example.a", "1.0.0", &[WRITE], &[WRITE]));
    assert_eq!(rig.call(&page, "system.audio.set", volume(10))["ok"], true);

    // Half its life later the page gets another one; the old one still counts
    // for what was under way.
    rig.wait(TOKEN_LIFETIME / 2);
    let sent = rig.poll();
    let (id, text) = &sent[0];
    assert_eq!((sent.len(), *id), (1, page.id));
    let next = text.strip_prefix("glint.token ").unwrap().to_owned();
    assert_ne!(next, page.token);
    assert_eq!(rig.call(&page, "system.audio.set", volume(11))["ok"], true);

    rig.wait(TOKEN_LIFETIME / 2);
    let late = rig.call(&page, "system.audio.set", volume(12));
    assert_eq!(refused(&late), "permission-denied");
    let renewed = rig.send(page.id, &next, "system.audio.set", volume(13));
    assert_eq!(renewed["ok"], true);

    // Without anybody polling, the page falls silent instead of living on.
    rig.wait(TOKEN_LIFETIME);
    let silent = rig.send(page.id, &next, "system.audio.set", volume(14));
    assert_eq!(refused(&silent), "permission-denied");
    assert_eq!(rig.system.done.len(), 3);
}

#[test]
fn a_token_works_only_from_its_own_page_and_document() {
    let mut rig = Rig::new(&[WRITE]);
    let allowed = rig.open(scope("dev.example.a", "1.0.0", &[WRITE], &[WRITE]));
    let other = rig.open(scope("dev.example.b", "1.0.0", &[WRITE], &[]));
    // The other theme got hold of the token. Its own page sends it.
    let stolen = rig.send(other.id, &allowed.token, "system.audio.set", volume(99));
    assert_eq!(refused(&stolen), "permission-denied");
    for guess in [
        "",
        "0",
        "x".repeat(32).as_str(),
        "00000000000000000000000000000000",
    ] {
        let answer = rig.send(other.id, guess, "system.audio.set", volume(99));
        assert_eq!(refused(&answer), "permission-denied");
    }
    // A reload is a new document: what the old one left behind is over.
    rig.bridge.close(allowed.id);
    let reloaded = rig.open(scope("dev.example.a", "1.0.0", &[WRITE], &[WRITE]));
    assert_ne!(reloaded.token, allowed.token);
    for page in [allowed.id, reloaded.id] {
        let replayed = rig.send(page, &allowed.token, "system.audio.set", volume(99));
        assert_ne!(replayed["ok"], true);
    }
    assert!(rig.system.done.is_empty());
    assert_eq!(
        rig.call(&reloaded, "system.audio.set", volume(20))["ok"],
        true
    );
}

#[test]
fn each_capability_has_to_be_declared_allowed_and_there() {
    let mut rig = Rig::new(&[READ, WRITE]);
    // Undeclared, though the user allowed it to this theme by mistake.
    let undeclared = rig.open(scope("dev.example.a", "1.0.0", &[READ], &[READ, WRITE]));
    let answer = rig.call(&undeclared, "system.audio.set", volume(99));
    assert_eq!(refused(&answer), "permission-denied");
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("declare")
    );

    // Declared, but the consent is for another release of the same package and
    // for another package.
    let old = rig.open(scope("dev.example.b", "1.0.0", &[WRITE], &[WRITE]));
    let new = rig.open(scope("dev.example.b", "2.0.0", &[WRITE], &[]));
    let answer = rig.call(&new, "system.audio.set", volume(99));
    assert_eq!(refused(&answer), "permission-denied");
    assert!(rig.system.done.is_empty());
    assert_eq!(rig.call(&old, "system.audio.set", volume(30))["ok"], true);

    // Reading does not include changing.
    rig.set(WRITE, Availability::ReadOnly);
    let answer = rig.call(&old, "system.audio.set", volume(99));
    assert_eq!(refused(&answer), "unsupported");
    let gone = Availability::unavailable(UnavailableKind::HardwareUnavailable, "no device");
    rig.set(WRITE, gone.unwrap());
    let answer = rig.call(&old, "system.audio.set", volume(99));
    assert_eq!(refused(&answer), "unavailable");
    assert_eq!(rig.system.done.len(), 1);
}

#[test]
fn taking_a_permission_back_ends_the_token_and_the_readings() {
    let mut rig = Rig::new(&[READ, WRITE]);
    let page = rig.open(scope(
        "dev.example.a",
        "1.0.0",
        &[READ, WRITE],
        &[READ, WRITE],
    ));
    let other = rig.open(scope("dev.example.b", "1.0.0", &[READ], &[READ]));
    for page in [&page, &other] {
        rig.call(page, "events.subscribe", json!({ "topics": ["audio"] }));
    }
    rig.call(
        &page,
        "capabilities.subscribe",
        json!({ "ids": [READ, WRITE] }),
    );
    rig.publish(SystemEvent::Volume(Volume::new(41, false).unwrap()));
    assert_eq!(rig.messages(&page)[0]["event"]["percent"], 41);

    let digest = scope("dev.example.a", "1.0.0", &[], &[]).release.digest;
    rig.bridge
        .set_grants(digest.as_str(), &ids(&[WRITE]), rig.now)
        .unwrap();
    rig.publish(SystemEvent::Volume(Volume::new(42, false).unwrap()));
    // The old document token is over at once; the page has a new one waiting.
    let answer = rig.call(&page, "system.audio.set", volume(5));
    assert_eq!(refused(&answer), "permission-denied");

    let sent = rig.poll();
    let texts: Vec<&str> = sent
        .iter()
        .filter(|(id, _)| *id == page.id)
        .map(|(_, text)| text.as_str())
        .collect();
    let next = texts
        .iter()
        .find_map(|text| text.strip_prefix("glint.token "))
        .unwrap()
        .to_owned();
    let told: Vec<serde_json::Value> = texts
        .iter()
        .filter_map(|text| serde_json::from_str(text).ok())
        .collect();
    assert_eq!(told.len(), 2, "{told:?}");
    let closed = told.iter().find(|m| m["type"] == "closed").unwrap();
    assert_eq!(closed["error"]["kind"], "permission-denied");
    let changed = told.iter().find(|m| m["type"] == "capabilities").unwrap();
    let state = &changed["capabilities"][0]["availability"]["state"];
    assert_eq!(state, "permission-required");
    // The other theme keeps its readings.
    assert!(
        sent.iter()
            .any(|(id, text)| *id == other.id && text.contains("42"))
    );

    let again = rig.send(
        page.id,
        &next,
        "events.snapshot",
        json!({ "topics": ["audio"] }),
    );
    assert_eq!(refused(&again), "permission-denied");
    let write = rig.send(page.id, &next, "system.audio.set", volume(50));
    assert_eq!(write["ok"], true);
}

#[test]
fn a_flood_is_cut_off_and_costs_only_the_page_that_sends_it() {
    let mut rig = Rig::new(&[WRITE]);
    let loud = rig.open(scope("dev.example.a", "1.0.0", &[WRITE], &[WRITE]));
    let quiet = rig.open(scope("dev.example.b", "1.0.0", &[WRITE], &[WRITE]));
    for _ in 0..REQUEST_BURST {
        assert_eq!(rig.call(&loud, "system.audio.set", volume(1))["ok"], true);
    }
    let answer = rig.call(&loud, "system.audio.set", volume(1));
    assert_eq!(refused(&answer), "unavailable");
    // Junk counts as well.
    for _ in 0..REQUEST_BURST + 10 {
        assert!(rig.post(quiet.id, "glint.bridge x {").is_none());
    }
    let answer = rig.call(&quiet, "system.audio.set", volume(2));
    assert_eq!(refused(&answer), "unavailable");
    rig.wait(Duration::from_secs(1));
    assert_eq!(rig.call(&quiet, "system.audio.set", volume(2))["ok"], true);

    let page = rig.open(scope("dev.example.c", "1.0.0", &[], &[]));
    for _ in 0..MAX_SUBSCRIPTIONS {
        let answer = rig.call(&page, "theme.channel.subscribe", json!({ "channel": "a" }));
        assert_eq!(answer["ok"], true);
    }
    let answer = rig.call(&page, "theme.channel.subscribe", json!({ "channel": "a" }));
    assert_eq!(refused(&answer), "failure");
}

#[test]
fn there_is_no_method_for_files_programs_or_addresses() {
    let mut rig = Rig::new(&[WRITE]);
    let page = rig.open(scope("dev.example.a", "1.0.0", &[WRITE], &[WRITE]));
    for (method, params) in [
        ("fs.read", json!({ "path": "/etc/passwd" })),
        ("shell.exec", json!({ "command": "calc" })),
        ("http.get", json!({ "url": "https://example.com/" })),
        ("theme.storage.dump", json!({})),
        ("system.audio.set", json!({ "percent": 101 })),
        ("system.audio.set", json!({})),
        (
            "system.audio.set",
            json!({ "percent": 5, "package": "dev.example.b" }),
        ),
        ("theme.storage.get", json!({ "key": "../../x" })),
        (
            "theme.storage.get",
            json!({ "key": "k", "origin": "local" }),
        ),
        (
            "theme.storage.set",
            json!({ "key": "k", "value": { "a": 1 } }),
        ),
        ("theme.storage.set", json!({ "key": "k", "value": null })),
        (
            "theme.storage.set",
            json!({ "key": "k", "value": "x".repeat(1025) }),
        ),
        ("surfaces.toggle", json!({ "id": "../panel" })),
        ("events.subscribe", json!({ "topics": ["audio", "audio"] })),
        ("events.subscribe", json!({ "topics": [] })),
        ("capabilities.get", json!({ "id": "system.files.read" })),
        ("desktop.workspaces.switch", json!({ "index": 0 })),
        ("theme.context.get", json!({ "surface": "launcher" })),
    ] {
        let answer = rig.call(&page, method, params.clone());
        assert_eq!(refused(&answer), "unsupported", "{method} {params}");
    }
    let undeclared = rig.call(&page, "surfaces.toggle", json!({ "id": "dock" }));
    assert_eq!(refused(&undeclared), "permission-denied");
    assert!(rig.system.done.is_empty());

    // Text that nobody could answer gets no answer.
    let token = page.token.clone();
    for text in [
        String::new(),
        "attempts:1".to_owned(),
        format!("glint.bridge {token}"),
        format!("glint.bridge {token} null"),
        format!(
            r#"glint.bridge {token} {{"version":1,"requestId":"","method":"a","params":{{}}}}"#
        ),
        format!(
            r#"glint.bridge {token} {{"version":1,"requestId":"a","method":"a","params":"{}"}}"#,
            "x".repeat(70_000)
        ),
    ] {
        assert!(rig.post(page.id, &text).is_none());
    }
}
