//! CRT-005, CRT-006, MGR-003, RND-004: what the simulated desktop shows after an
//! edit, on another platform, beside another version and after a crash.

mod support;

use std::fs;

use glint_preview::{CapabilityFixture, Monitor, PlatformProfile, Theme};
use serde_json::{Value, json};
use support::{Stage, load, write_theme};

struct Folder(tempfile::TempDir);

impl Folder {
    fn new(surfaces: &[&str]) -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        write_theme(&folder.path(), "1.0.0", surfaces);
        folder
    }

    fn path(&self) -> std::path::PathBuf {
        self.0.path().join("theme")
    }

    fn load(&self) -> Theme {
        load(&self.path(), self.0.path())
    }

    fn edit(&self, file: &str, from: &str, to: &str) -> Theme {
        let path = self.path().join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file}: {text}");
        fs::write(path, text.replace(from, to)).unwrap();
        self.load()
    }
}

fn on(platform: &str) -> CapabilityFixture {
    CapabilityFixture {
        platform: PlatformProfile::find(platform).unwrap(),
        ..CapabilityFixture::default()
    }
}

#[test]
fn an_edit_loads_only_the_surface_that_changed() {
    let folder = Folder::new(&["panel", "launcher"]);
    let mut stage = Stage::open(vec![folder.load()], on("linux:hyprland"));
    let (panel, launcher) = (stage.frame("panel"), stage.frame("launcher"));
    let token = stage.load(&panel);
    let set = json!({ "key": "accent", "value": "silver" });
    assert_eq!(
        stage.call(&panel, &token, "theme.storage.set", set)["ok"],
        true
    );

    let edited = folder.edit("launcher.html", "<p>launcher</p>", "<p>changed</p>");
    assert_eq!(stage.preview.replace(edited), ["launcher"]);
    let loaded = stage.frame("launcher");
    assert_ne!(loaded["id"], launcher["id"]);
    let page = stage.get(loaded["url"].as_str().unwrap()).body;
    assert!(page.contains("<p>changed</p>"));
    // The panel's document and its connection live on, and it can still load files.
    assert_eq!(stage.frame("panel"), panel);
    let get = json!({ "key": "accent" });
    let kept = stage.call(&panel, &token, "theme.storage.get", get.clone());
    assert_eq!(kept["value"], "silver");
    let url = panel["url"]
        .as_str()
        .unwrap()
        .replace("panel.html", "shared.css");
    assert_eq!(stage.get(&url).status, 200);

    // Surfaces of two states of the theme still talk to each other.
    let other = stage.load(&loaded);
    let publish = json!({ "channel": "open", "value": true });
    assert_eq!(
        stage.call(&panel, &token, "theme.channel.publish", publish)["ok"],
        true
    );
    let heard = stage.call(
        &loaded,
        &other,
        "theme.channel.subscribe",
        json!({ "channel": "open" }),
    );
    assert_eq!(heard["value"], true);

    // What both use loads both, and settings outlive that.
    let edited = folder.edit("shared.css", "margin: 0", "margin: 1px");
    assert_eq!(stage.preview.replace(edited), ["panel", "launcher"]);
    let panel = stage.frame("panel");
    let token = stage.load(&panel);
    assert_eq!(
        stage.call(&panel, &token, "theme.storage.get", get)["value"],
        "silver"
    );
    // The same files again load nothing.
    assert!(stage.preview.replace(folder.load()).is_empty());
}

#[test]
fn a_broken_state_is_told_and_the_last_good_one_stays() {
    let folder = Folder::new(&["panel"]);
    let stage = Stage::open(vec![folder.load()], on("windows"));
    let panel = stage.frame("panel");
    let revision = stage.state()["revision"].as_u64().unwrap();
    stage
        .preview
        .show_problem("GLINT_TEST", Some("/surfaces/panel"), "wrong");
    let state = stage.state();
    assert_eq!(
        state["problem"],
        json!({ "code": "GLINT_TEST", "pointer": "/surfaces/panel", "message": "wrong" })
    );
    assert_eq!(state["revision"], revision + 1);
    assert_eq!(stage.frame("panel"), panel);
    stage.preview.replace(folder.load());
    assert_eq!(stage.state()["problem"], Value::Null);
}

#[test]
fn each_platform_shows_what_it_has() {
    let folder = Folder::new(&["panel", "workspace-switcher"]);
    let stage = Stage::open(vec![folder.load()], on("linux:hyprland"));
    let desktop = || stage.state()["desktops"][0].clone();
    assert_eq!(desktop()["frames"].as_array().unwrap().len(), 2);
    assert_eq!(desktop()["disabled"], json!([]));
    assert_eq!(desktop()["warnings"], json!([]));

    for platform in ["macos", "windows"] {
        assert_eq!(stage.post("platform", json!(platform)).status, 200);
        let desktop = desktop();
        assert_eq!(desktop["frames"].as_array().unwrap().len(), 1, "{platform}");
        let disabled = &desktop["disabled"][0];
        assert_eq!(disabled["surface"], "workspace-switcher");
        let reason = disabled["reason"].as_str().unwrap();
        assert!(
            reason.starts_with("needs surface.workspace-switcher:"),
            "{reason}"
        );
        let warnings = desktop["warnings"].to_string();
        assert!(
            warnings.contains("the theme uses desktop.workspaces.switch, which is missing here"),
            "{warnings}"
        );
    }
    assert!(
        stage.state()["disclaimer"]
            .as_str()
            .unwrap()
            .contains("does not certify")
    );
}

#[test]
fn monitors_have_their_own_size_and_scale() {
    let folder = Folder::new(&["panel", "launcher"]);
    let theme = folder.edit(
        "glint.json",
        "\"width\": 400",
        "\"monitor\": \"all\", \"width\": 400",
    );
    let fixture = CapabilityFixture {
        monitors: Monitor::parse_list("2560x1440@2,1920x1080").unwrap(),
        ..on("windows")
    };
    let stage = Stage::open(vec![theme], fixture);
    let state = stage.state();
    assert_eq!(state["monitors"][0]["width"], 1280.0);
    assert_eq!(state["monitors"][1]["x"], 1280.0);
    let frames = state["desktops"][0]["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 3, "a panel, and a launcher on each monitor");
    // In logical pixels, in the middle of what the panel leaves free.
    assert_eq!(
        (&frames[0]["width"], &frames[0]["height"]),
        (&json!(1280.0), &json!(40.0))
    );
    assert_eq!(
        (&frames[1]["x"], &frames[1]["y"]),
        (&json!(440.0), &json!(230.0))
    );
    assert_eq!(
        (&frames[2]["x"], &frames[2]["y"]),
        (&json!(2040.0), &json!(390.0))
    );
}

/// A11Y-004: whoever tries out larger text sees windows with room for it, and pages
/// that follow the other settings without loading again.
#[test]
fn a_person_can_try_out_accessibility_settings() {
    let folder = Folder::new(&["panel", "launcher"]);
    let mut stage = Stage::open(vec![folder.load()], on("windows"));
    // The browser of this test asks for less motion.
    assert_eq!(
        stage.state()["needs"],
        json!({ "motion": true, "contrast": false, "text": 100 })
    );
    let before = stage.frame("launcher");
    let token = stage.load(&before);
    let context = stage.call(&before, &token, "theme.context.get", json!({}));
    assert_eq!(context["value"]["reducedMotion"], true);
    let needs = |text| json!({ "motion": false, "contrast": true, "text": text });
    assert_eq!(stage.post("needs", needs(100)).status, 200);
    assert_eq!(stage.frame("launcher")["id"], before["id"]);
    let context = stage.call(&before, &token, "theme.context.get", json!({}));
    assert_eq!(context["value"]["reducedMotion"], false);

    assert_eq!(stage.post("needs", needs(150)).status, 200);
    let after = stage.frame("launcher");
    assert_ne!(after["id"], before["id"], "it has another place now");
    let grown = |side: &str| after[side].as_f64().unwrap() / before[side].as_f64().unwrap();
    assert_eq!((grown("width"), grown("height")), (1.5, 1.5));
    let panel = stage.frame("panel");
    assert_eq!(
        (&panel["width"], &panel["height"]),
        (&json!(1920.0), &json!(60.0))
    );
    assert_eq!(stage.post("needs", json!({ "text": "huge" })).status, 400);
}

/// The frames of one surface share a process, so each of them reports its death.
#[test]
fn a_surface_on_two_monitors_dies_once() {
    let folder = Folder::new(&["panel", "launcher"]);
    let theme = folder.edit(
        "glint.json",
        "\"width\": 400",
        "\"monitor\": \"all\", \"width\": 400",
    );
    let fixture = CapabilityFixture {
        monitors: Monitor::parse_list("1920x1080,1920x1080").unwrap(),
        ..on("windows")
    };
    let stage = Stage::open(vec![theme], fixture);
    let launchers = || -> Vec<Value> {
        let frames = stage.state()["desktops"][0]["frames"].clone();
        let mine = |frame: &&Value| frame["surface"] == "launcher";
        frames
            .as_array()
            .unwrap()
            .iter()
            .filter(mine)
            .cloned()
            .collect()
    };
    let panel = stage.frame("panel");
    for death in 1..=5 {
        let mut frames = launchers();
        while frames.iter().any(|frame| frame["closed"] == true) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            frames = launchers();
        }
        assert_eq!(frames.len(), 2);
        for frame in &frames {
            stage.post("crash", json!({ "frame": frame["id"] }));
        }
        let state = stage.state();
        assert_eq!(state["notes"].as_array().unwrap().len(), death);
        assert_eq!(
            state["desktops"][0]["safeMode"],
            death == 5,
            "death {death}"
        );
        if death < 5 {
            assert!(launchers().iter().all(|frame| frame["closed"] == true));
            assert_eq!(stage.frame("panel"), panel, "the panel lives on");
        }
    }
}

#[test]
fn two_versions_stand_side_by_side() {
    let old = Folder::new(&["panel"]);
    let new = Folder::new(&["panel", "launcher"]);
    let newer = new.edit(
        "glint.json",
        "\"version\": \"1.0.0\"",
        "\"version\": \"2.0.0\"",
    );
    let stage = Stage::open(vec![old.load(), newer], on("windows"));
    let desktops = stage.state()["desktops"].clone();
    assert_eq!(desktops[0]["title"], "Fixture 1.0.0");
    assert_eq!(desktops[1]["title"], "Fixture 2.0.0");
    assert_eq!(desktops[1]["frames"].as_array().unwrap().len(), 2);
    let host = |desktop: &Value| {
        let url = desktop["frames"][0]["url"].as_str().unwrap();
        url[7..].split('/').next().unwrap().to_owned()
    };
    assert_ne!(host(&desktops[0]), host(&desktops[1]), "two origins");
}

#[test]
fn a_surface_that_keeps_crashing_gives_way_to_the_default_theme() {
    let folder = Folder::new(&["panel"]);
    let stage = Stage::open(vec![folder.load()], on("windows"));
    let mut pauses = Vec::new();
    let mut origins = std::collections::BTreeSet::new();
    for crash in 1..=5 {
        let mut frame = stage.frame("panel");
        while frame["closed"] == true {
            std::thread::sleep(std::time::Duration::from_millis(20));
            frame = stage.frame("panel");
        }
        stage.load(&frame);
        // A page that hangs keeps the process of its site.
        let url = frame["url"].as_str().unwrap();
        assert!(origins.insert(url.split('/').nth(2).unwrap().to_owned()));
        assert_eq!(
            stage.post("crash", json!({ "frame": frame["id"] })).status,
            200
        );
        let state = stage.state();
        assert_eq!(
            state["desktops"][0]["safeMode"],
            crash == 5,
            "crash {crash}"
        );
        pauses.push(state["notes"][crash - 1].as_str().unwrap().to_owned());
    }
    assert!(pauses[0].ends_with("loads again in 500 ms"), "{pauses:?}");
    assert!(pauses[3].ends_with("loads again in 4000 ms"));
    assert!(pauses[4].contains("safe mode"));
    let panel = stage.frame("panel");
    let page = stage.get(panel["url"].as_str().unwrap());
    assert!(
        page.body.contains("Glint"),
        "the default panel: {}",
        page.body
    );
    // An old frame crashing again changes nothing.
    stage.post("crash", json!({ "frame": 1 }));
    assert_eq!(stage.frame("panel")["closed"], false);

    // The next good state of the theme gets a new chance.
    let edited = folder.edit("panel.html", "<p>panel</p>", "<p>fixed</p>");
    assert_eq!(stage.preview.replace(edited), ["panel"]);
    assert_eq!(stage.state()["desktops"][0]["safeMode"], false);
}
