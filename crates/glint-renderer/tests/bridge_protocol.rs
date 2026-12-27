//! SDK-005: the bridge answers what `@glint/sdk` sends, on the fixtures both
//! sides share, and a theme's settings and channels are its own.

#[path = "support/bridge.rs"]
mod support;

use std::fs;
use std::path::Path;

use glint_events::{SystemEvent, Volume, Workspaces};
use glint_platform::{Accessibility, CapabilitySnapshot};
use glint_renderer::bridge::{MAX_CHANNELS, MAX_SETTINGS, PageScope};
use glint_storage::Storage;
use serde_json::{Value, json};
use support::{Page, Rig, refused, scope};

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/bridge-fixtures");
    serde_json::from_str(&fs::read_to_string(path.join(name)).unwrap()).unwrap()
}

fn plain(id: &str, version: &str) -> PageScope {
    scope(id, version, &[], &[])
}

#[test]
fn every_exchange_of_the_sdk_is_answered_as_written() {
    let fixture = fixture("exchanges.json");
    let list = |key: &str| -> Vec<&str> {
        let values = fixture["host"][key].as_array().unwrap();
        values.iter().map(|value| value.as_str().unwrap()).collect()
    };
    let system = fixture["host"]["system"].as_object().unwrap();
    let supported: Vec<&str> = system.keys().map(String::as_str).collect();
    let mut rig = Rig::new(&supported);
    let page = rig.open(scope(
        "dev.example.a",
        "1.0.0",
        &list("declared"),
        &list("granted"),
    ));
    // Somebody already watches the volume, so its last value is known.
    let watcher = rig.open(scope(
        "dev.example.b",
        "1.0.0",
        &["system.audio.read"],
        &["system.audio.read"],
    ));
    rig.call(&watcher, "events.subscribe", json!({ "topics": ["audio"] }));
    rig.publish(SystemEvent::Volume(Volume::new(40, false).unwrap()));

    for exchange in fixture["exchanges"].as_array().unwrap() {
        let name = &exchange["name"];
        let request = &exchange["request"];
        let method = request["method"].as_str().unwrap();
        let answer = rig.call(&page, method, request["params"].clone());
        match exchange.get("error") {
            Some(kind) => assert_eq!(refused(&answer), kind.as_str().unwrap(), "{name}"),
            None => assert_eq!(answer["value"], exchange["value"], "{name}: {answer}"),
        }
    }
    let done = rig.system.done.join(", ");
    assert_eq!(
        done,
        "toggle launcher, show launcher, close launcher, shut down, restart true, brightness 70, audio Some(55) None, audio None Some(true)"
    );
}

#[test]
fn each_topic_and_write_needs_the_capability_the_sdk_expects() {
    let table = fixture("requirements.json");
    let everything: Vec<&str> = table["topics"]
        .as_object()
        .unwrap()
        .values()
        .chain(table["writes"].as_object().unwrap().values())
        .filter_map(Value::as_str)
        .collect();
    for (topic, capability) in table["topics"].as_object().unwrap() {
        let capability = capability.as_str();
        let without: Vec<&str> = everything
            .iter()
            .copied()
            .filter(|id| Some(*id) != capability)
            .collect();
        let mut rig = Rig::new(&everything);
        let page = rig.open(scope("dev.example.a", "1.0.0", &everything, &without));
        let answer = rig.call(&page, "events.snapshot", json!({ "topics": [topic] }));
        assert_eq!(answer["ok"], capability.is_none(), "{topic}");
        let only: Vec<&str> = capability.into_iter().collect();
        let page = rig.open(scope("dev.example.b", "1.0.0", &only, &only));
        let answer = rig.call(&page, "events.snapshot", json!({ "topics": [topic] }));
        assert_eq!(answer["ok"], true, "{topic}");
    }
    for (method, capability) in table["writes"].as_object().unwrap() {
        let without: Vec<&str> = everything
            .iter()
            .copied()
            .filter(|id| *id != capability.as_str().unwrap())
            .collect();
        let mut rig = Rig::new(&everything);
        let page = rig.open(scope("dev.example.a", "1.0.0", &everything, &without));
        let params = match method.as_str() {
            "system.audio.set" | "system.brightness.set" => json!({ "percent": 1 }),
            "system.power.sleep" => json!({}),
            "system.power.shutdown" => json!({ "restart": false }),
            _ => json!({ "index": 1 }),
        };
        assert_eq!(
            refused(&rig.call(&page, method, params)),
            "permission-denied"
        );
    }
}

#[test]
fn readings_keep_their_shape_and_order() {
    let all = [
        "system.battery.read",
        "system.network.read",
        "desktop.workspaces.read",
    ];
    let mut rig = Rig::new(&all);
    let page = rig.open(scope("dev.example.a", "1.0.0", &all, &all));
    let topics = json!({ "topics": ["battery", "clock", "network", "workspaces"] });
    let opened = rig.call(&page, "events.subscribe", topics);
    assert_eq!(opened["value"], json!({ "sequence": 0, "values": [] }));
    rig.publish(SystemEvent::Battery(
        glint_events::Battery::new(80, true).unwrap(),
    ));
    rig.publish(SystemEvent::Clock { unix_seconds: 60 });
    rig.publish(SystemEvent::Network { online: false });
    rig.publish(SystemEvent::Workspaces(Workspaces::new(2, 3).unwrap()));
    let messages = rig.messages(&page);
    let events: Vec<&Value> = messages.iter().map(|message| &message["event"]).collect();
    assert_eq!(
        events,
        [
            &json!({ "topic": "battery", "percent": 80, "charging": true }),
            &json!({ "topic": "clock", "unixSeconds": 60 }),
            &json!({ "topic": "network", "online": false }),
            &json!({ "topic": "workspaces", "active": 2, "count": 3 }),
        ]
    );
    for (at, message) in messages.iter().enumerate() {
        assert_eq!(message["type"], "update");
        assert_eq!(message["sequence"], at + 1);
        assert_eq!(message["requestId"], opened["requestId"]);
    }
    // More than fits: the page starts over from a snapshot instead of a gap.
    for second in 0..20 {
        rig.publish(SystemEvent::Clock {
            unix_seconds: second,
        });
    }
    let messages = rig.messages(&page);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["type"], "snapshot");

    let close = json!({
        "version": 1, "requestId": opened["requestId"],
        "method": "subscription.close", "params": {},
    });
    assert!(
        rig.post(page.id, &format!("glint.bridge {} {close}", page.token))
            .is_none()
    );
    assert!(rig.messages(&page).is_empty());
}

fn store(rig: &mut Rig, page: &Page, key: &str, value: Value) -> Value {
    let params = json!({ "key": key, "value": value });
    rig.call(page, "theme.storage.set", params)
}

fn stored(rig: &mut Rig, page: &Page, key: &str) -> Value {
    rig.call(page, "theme.storage.get", json!({ "key": key }))["value"].clone()
}

#[test]
fn a_package_cannot_read_what_another_one_stored() {
    let mut rig = Rig::new(&[]);
    let first = rig.open(plain("dev.example.a", "1.0.0"));
    let second = rig.open(plain("dev.example.b", "1.0.0"));
    // The same ID from somewhere else is another package.
    let mut elsewhere = plain("dev.example.a", "1.0.0");
    elsewhere.release.origin =
        glint_schema::PackageOrigin::registry("https://registry.example/themes").unwrap();
    let elsewhere = rig.open(elsewhere);

    store(&mut rig, &first, "format", json!("24h"));
    for page in [&second, &elsewhere] {
        assert_eq!(stored(&mut rig, page, "format"), Value::Null);
        store(&mut rig, page, "format", json!(12));
    }
    assert_eq!(stored(&mut rig, &first, "format"), "24h");

    // An update keeps them, and so does a restart.
    let updated = rig.open(plain("dev.example.a", "2.0.0"));
    assert_eq!(stored(&mut rig, &updated, "format"), "24h");
    let db = Storage::open(&rig.paths).unwrap();
    let rows: i64 = db
        .connection()
        .query_row("SELECT count(*) FROM theme_settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 3);

    for value in [json!(true), json!(-1.5), json!(7), json!("ü 🌙"), json!("")] {
        assert_eq!(store(&mut rig, &first, "format", value.clone())["ok"], true);
        assert_eq!(stored(&mut rig, &first, "format"), value);
    }
}

#[test]
fn a_package_has_a_limited_number_of_settings() {
    let mut rig = Rig::new(&[]);
    let page = rig.open(plain("dev.example.a", "1.0.0"));
    for n in 0..MAX_SETTINGS {
        rig.wait(std::time::Duration::from_millis(20));
        assert_eq!(
            store(&mut rig, &page, &format!("k{n}"), json!(n))["ok"],
            true
        );
    }
    assert_eq!(
        refused(&store(&mut rig, &page, "more", json!(1))),
        "failure"
    );
    assert_eq!(store(&mut rig, &page, "k0", json!("changed"))["ok"], true);
    assert_eq!(stored(&mut rig, &page, "k0"), "changed");
    let other = rig.open(plain("dev.example.b", "1.0.0"));
    assert_eq!(store(&mut rig, &other, "k0", json!(1))["ok"], true);
}

#[test]
fn a_channel_connects_the_surfaces_of_one_release_only() {
    let mut rig = Rig::new(&[]);
    let panel = rig.open(plain("dev.example.a", "1.0.0"));
    let center = rig.open(plain("dev.example.a", "1.0.0"));
    let other = rig.open(plain("dev.example.b", "1.0.0"));
    let channel = json!({ "channel": "page" });
    for page in [&center, &other] {
        let answer = rig.call(page, "theme.channel.subscribe", channel.clone());
        assert_eq!(answer["value"], Value::Null);
    }
    let publish = |rig: &mut Rig, name: &str| {
        let params = json!({ "channel": name, "value": "power" });
        rig.call(&panel, "theme.channel.publish", params)
    };
    assert_eq!(publish(&mut rig, "page")["ok"], true);
    let sent = rig.poll();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, center.id);
    let message: Value = serde_json::from_str(&sent[0].1).unwrap();
    assert_eq!(
        (&message["type"], &message["value"]),
        (&json!("value"), &json!("power"))
    );

    for n in 1..MAX_CHANNELS {
        assert_eq!(publish(&mut rig, &format!("c{n}"))["ok"], true);
    }
    assert_eq!(refused(&publish(&mut rig, "more")), "failure");

    // The last value goes with the last surface.
    rig.bridge.close(panel.id);
    rig.bridge.close(center.id);
    let page = rig.open(plain("dev.example.a", "1.0.0"));
    let answer = rig.call(&page, "theme.channel.subscribe", channel);
    assert_eq!(answer["value"], Value::Null);
}

#[test]
fn context_and_tokens_say_what_the_host_knows() {
    let mut rig = Rig::new(&["system.audio.read"]);
    let both = ["system.audio.read", "system.network.read"];
    let page = rig.open(scope("dev.example.a", "1.0.0", &both, &both));
    let context = rig.call(&page, "theme.context.get", json!({}))["value"].clone();
    assert_eq!(context["reducedMotion"], true);
    // Allowed but not there is not a grant the theme can use.
    assert_eq!(context["grants"], json!(["system.audio.read"]));
    let tokens = rig.call(&page, "theme.tokens.get", json!({}))["value"].clone();
    assert_eq!(tokens["scheme"], "dark");
    let values = tokens["values"].as_object().unwrap();
    assert!(values["text.primary"].as_str().unwrap().starts_with('#'));
    assert!(values.contains_key("space.md"));
}

/// A11Y-004: the page is told what the user needs, and drawn with it from its first
/// moment, whatever the theme's own files say.
#[test]
fn the_users_accessibility_settings_come_before_the_theme() {
    let settings = |more_contrast, text_percent| {
        CapabilitySnapshot::empty("fixture").with_accessibility(Accessibility {
            reduced_motion: more_contrast,
            more_contrast,
            text_percent,
            ..Accessibility::default()
        })
    };
    let mut rig = Rig::new(&[]);
    rig.bridge.set_capabilities(settings(true, 200));
    let mut calm = plain("dev.example.a", "1.0.0");
    calm.context.reduced_motion = false;
    let (id, script) = rig.bridge.open(calm.clone(), rig.now).unwrap();
    for rule in [
        "--glint-motion-duration-fast: 0ms !important;",
        "--glint-font-size-base: 26px !important;",
        "--glint-border-default: #fafafa !important;",
        "animation-iteration-count: 1 !important;",
    ] {
        assert!(script.contains(rule), "{rule} is not in {script}");
    }
    let token = script.split("let token = '").nth(1).unwrap()[..32].to_owned();
    let page = Page { id, token };
    let tokens = rig.call(&page, "theme.tokens.get", json!({}))["value"].clone();
    assert_eq!(tokens["values"]["motion.duration.slow"], "0ms");
    assert_eq!(tokens["values"]["font.size.small"], "22px");
    assert_eq!(tokens["values"]["text.primary"], "#fafafa", "clear already");
    let context = rig.call(&page, "theme.context.get", json!({}))["value"].clone();
    assert_eq!(context["reducedMotion"], true);

    // An open page follows a change, once.
    assert!(rig.poll().is_empty());
    rig.bridge.set_capabilities(settings(false, 100));
    assert_eq!(rig.poll(), [(id, "glint.style ".to_owned())]);
    assert!(rig.poll().is_empty());
    let context = rig.call(&page, "theme.context.get", json!({}))["value"].clone();
    assert_eq!(context["reducedMotion"], false);
    let (late, script) = rig.bridge.open(calm, rig.now).unwrap();
    assert!(script.contains("sheet.replaceSync(\"\")"), "{script}");

    // A page that was still loading during a change hears of it when it listens.
    rig.bridge.set_capabilities(settings(true, 100));
    assert_eq!(rig.poll().len(), 2, "both pages are told");
    let mut listens = || {
        rig.bridge
            .receive(late, "glint.listening", &mut rig.system, rig.now)
    };
    let style = listens().unwrap();
    assert!(
        style.starts_with("glint.style @layer glint { :root { ")
            && style.contains("--glint-motion-duration-fast: 0ms !important;"),
        "{style}"
    );
    assert_eq!(listens(), None, "once is enough");
}
