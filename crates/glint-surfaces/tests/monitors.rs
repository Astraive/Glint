//! PRF-005: keys that follow a monitor, and the user's places over the monitors
//! that are connected: docked, undocked, at another socket, unknown.
//!
//! The monitors and their EDID blocks are made up here. Run with
//! `cargo test -p glint-surfaces --test monitors`.

use std::collections::BTreeMap;

use glint_surfaces::{
    DisplayGeometry, DisplayIdentity, DisplayRotation, DisplayTopology, LayoutError, LayoutRequest,
    LogicalPoint, PhysicalInsets, PhysicalRect, PlaceOverride, ResolvedPlacement,
    SurfaceDefinition, SurfacePlacement, SurfacePlaces, display_keys,
};
use serde_json::{Value, json};

fn identity(vendor: &str, serial: &str, connector: &str) -> DisplayIdentity {
    DisplayIdentity {
        vendor: vendor.into(),
        model: "Fixture 27".into(),
        serial: serial.into(),
        connector: connector.into(),
    }
}

/// An EDID block of the maker `GLT`, model 0x2701.
fn edid(serial: u32, text: &str) -> Vec<u8> {
    let mut block = vec![0; 128];
    block[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
    let letters = [b'G', b'L', b'T'].map(|letter| u16::from(letter - b'@'));
    let vendor = (letters[0] << 10) | (letters[1] << 5) | letters[2];
    block[8..10].copy_from_slice(&vendor.to_be_bytes());
    block[10..12].copy_from_slice(&0x2701_u16.to_le_bytes());
    block[12..16].copy_from_slice(&serial.to_le_bytes());
    if !text.is_empty() {
        block[72..77].copy_from_slice(&[0, 0, 0, 0xFF, 0]);
        let line = format!("{text}\n");
        block[77..77 + line.len()].copy_from_slice(line.as_bytes());
    }
    block
}

fn placement(id: &str, placement: Value) -> SurfacePlacement {
    let surface = json!({ "entry": "surface.html", "placement": placement });
    SurfaceDefinition::parse(id, &surface).unwrap().placement
}

fn display(id: &str, x: f64, size: (u32, u32)) -> DisplayGeometry {
    DisplayGeometry {
        id: id.into(),
        logical_origin: LogicalPoint { x, y: 0.0 },
        native_size: size,
        scale: 1.0,
        rotation: DisplayRotation::Deg0,
        work_area: PhysicalRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        },
        safe_insets: PhysicalInsets::default(),
        reservation_insets: PhysicalInsets::default(),
    }
}

fn topology(primary: Option<&str>, displays: Vec<DisplayGeometry>) -> DisplayTopology {
    DisplayTopology {
        displays,
        primary: primary.map(Into::into),
        active: None,
    }
}

fn shown(placement: Option<SurfacePlacement>) -> PlaceOverride {
    PlaceOverride {
        visible: true,
        placement,
    }
}

fn hidden() -> PlaceOverride {
    PlaceOverride {
        visible: false,
        placement: None,
    }
}

fn on(monitors: &[(&str, PlaceOverride)]) -> SurfacePlaces {
    SurfacePlaces {
        monitors: monitors
            .iter()
            .map(|(key, place)| ((*key).to_owned(), place.clone()))
            .collect(),
        workspaces: BTreeMap::new(),
    }
}

/// Where the surface really is, on every monitor. Never outside one.
fn bounds(
    places: &SurfacePlaces,
    placement: &SurfacePlacement,
    displays: &DisplayTopology,
) -> Vec<ResolvedPlacement> {
    places
        .on(placement, displays, None)
        .unwrap()
        .iter()
        .flat_map(|place| {
            let mut request = LayoutRequest::new(&place.placement);
            request.display_override = Some(&place.display);
            let resolved = SurfacePlacement::resolve(displays, &request).unwrap();
            for at in &resolved {
                assert_eq!(at.display_id, place.display);
                let (inner, outer) = (at.bounds, at.display_bounds);
                assert!(inner.x >= outer.x && inner.y >= outer.y, "{at:?}");
                assert!(inner.x + inner.width <= outer.x + outer.width, "{at:?}");
                assert!(inner.y + inner.height <= outer.y + outer.height, "{at:?}");
            }
            resolved
        })
        .collect()
}

#[test]
fn a_key_follows_the_monitor_and_names_nobody() {
    let desk = |connector| identity("Acme", "SN-4711", connector);
    let laptop = identity("Lap", "", "eDP-1");
    let docked = display_keys(&[laptop.clone(), desk("DP-3")]);
    // Another socket, another order, and next to a third one.
    let moved = display_keys(&[
        identity("Else", "9", "DP-3"),
        desk("HDMI-A-1"),
        laptop.clone(),
    ]);
    assert_eq!(docked[1], moved[1]);
    assert_eq!(docked[0], moved[2]);
    assert_eq!(docked[1].len(), "display-".len() + 16);
    for key in docked.iter().chain(&moved) {
        for secret in ["acme", "4711", "lap", "fixture", "dp"] {
            assert!(!key.contains(secret), "{key}");
        }
        // `profile.json` takes it as it is.
        let letters = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        assert!(key.len() <= 64 && key.chars().all(letters), "{key}");
    }
    assert_eq!(format!("{laptop:?}"), "DisplayIdentity { .. }");
}

#[test]
fn monitors_that_say_the_same_or_nothing_still_have_keys_of_their_own() {
    let twin = |connector| identity("Acme", "", connector);
    let keys = display_keys(&[twin("DP-2"), twin("DP-1")]);
    assert_eq!(keys[0], format!("{}-2", keys[1]));
    assert_eq!(display_keys(&[twin("DP-1"), twin("DP-2")])[0], keys[1]);

    let blank = |connector: &str| DisplayIdentity {
        connector: connector.into(),
        ..DisplayIdentity::default()
    };
    let keys = display_keys(&[blank("Virtual-1"), blank("-+-"), blank("")]);
    assert_eq!(keys, ["output-virtual-1", "output-2", "output"]);
}

#[test]
fn an_edid_block_gives_the_identity() {
    let keys = |blocks: &[Vec<u8>]| {
        let read = |(n, block): (usize, &Vec<u8>)| {
            DisplayIdentity::from_edid(block, format!("DP-{n}")).unwrap()
        };
        display_keys(&blocks.iter().enumerate().map(read).collect::<Vec<_>>())
    };
    let one = edid(77, "");
    let two = edid(78, "");
    let text = edid(0, "ABC123");
    let first = keys(&[one.clone(), two.clone(), text.clone()]);
    let again = keys(&[text, one.clone(), two]);
    assert_eq!(
        [&first[2], &first[0], &first[1]],
        [&again[0], &again[1], &again[2]]
    );
    let read = DisplayIdentity::from_edid(&one, "DP-1").unwrap();
    assert_eq!((read.vendor.as_str(), read.model.as_str()), ("GLT", "2701"));

    assert!(DisplayIdentity::from_edid(&one[..127], "DP-1").is_none());
    assert!(DisplayIdentity::from_edid(&[0; 128], "DP-1").is_none());
}

/// The ticket's case: a dock that the user put on the desk's monitor.
#[test]
fn a_surface_finds_its_monitor_again_and_waits_on_the_primary_one() {
    let desk = identity("Acme", "SN-4711", "DP-3");
    let laptop = identity("Lap", "1", "eDP-1");
    let keys = display_keys(&[laptop.clone(), desk.clone()]);
    let dock = placement(
        "dock",
        json!({ "kind": "floating", "anchor": "bottom", "width": 900, "height": 72 }),
    );
    let left = placement(
        "dock",
        json!({ "kind": "floating", "anchor": "left", "width": 72, "height": 1300 }),
    );
    let places = on(&[("primary", hidden()), (&keys[1], shown(Some(left)))]);

    let docked = topology(
        Some(&keys[0]),
        vec![
            display(&keys[0], 0.0, (1920, 1200)),
            display(&keys[1], 1920.0, (2560, 1440)),
        ],
    );
    let before = bounds(&places, &dock, &docked);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].display_id, keys[1]);
    assert_eq!(
        (before[0].bounds.x, before[0].bounds.height),
        (1920.0, 1300.0)
    );

    // Undocked: on the monitor that is there, in its size, not at x = 1920.
    let undocked = topology(Some(&keys[0]), vec![display(&keys[0], 0.0, (1920, 1200))]);
    let alone = bounds(&places, &dock, &undocked);
    assert_eq!(alone.len(), 1);
    assert_eq!(alone[0].display_id, keys[0]);
    assert_eq!((alone[0].bounds.x, alone[0].bounds.width), (0.0, 72.0));

    // Docked again at another socket, listed first, and left of the laptop.
    let again = display_keys(&[identity("Acme", "SN-4711", "HDMI-A-2"), laptop]);
    let back = topology(
        Some(&again[1]),
        vec![
            display(&again[0], -2560.0, (2560, 1440)),
            display(&again[1], 0.0, (1920, 1200)),
        ],
    );
    let after = bounds(&places, &dock, &back);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].display_id, keys[1]);
    assert_eq!(
        (after[0].bounds.x, after[0].bounds.height),
        (-2560.0, 1300.0)
    );
}

#[test]
fn an_unknown_monitor_changes_nothing_while_the_surface_is_somewhere() {
    let panel = placement("panel", json!({ "anchor": "top", "height": 40 }));
    let low = placement("panel", json!({ "anchor": "bottom", "height": 40 }));
    let one = topology(Some("a"), vec![display("a", 0.0, (1920, 1080))]);
    let places = on(&[("display-gone", shown(Some(low.clone())))]);
    let found = places.on(&panel, &one, None).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].placement, panel);
    // A role that nobody has is unknown too.
    let second = on(&[
        ("primary", hidden()),
        ("secondary", shown(Some(low.clone()))),
    ]);
    let found = second.on(&panel, &one, None).unwrap();
    assert_eq!(
        (found[0].display.as_str(), &found[0].placement),
        ("a", &low)
    );
    // Turned off on purpose is not the same.
    let off = on(&[("a", hidden()), ("display-gone", hidden())]);
    assert!(off.on(&panel, &one, None).unwrap().is_empty());
}

#[test]
fn a_monitor_s_own_key_wins_over_its_role_and_a_workspace_over_both() {
    let on_all = placement(
        "panel",
        json!({ "anchor": "top", "height": 40, "monitor": "all" }),
    );
    let primary = placement("panel", json!({ "anchor": "top", "height": 40 }));
    let tall = placement("panel", json!({ "anchor": "top", "height": 60 }));
    let low = placement("panel", json!({ "anchor": "bottom", "height": 50 }));
    let three = topology(
        Some("b"),
        vec![
            display("c", 3840.0, (1920, 1080)),
            display("a", 0.0, (1920, 1080)),
            display("b", 1920.0, (1920, 1080)),
        ],
    );
    let mut places = on(&[
        ("primary", shown(Some(tall.clone()))),
        ("secondary", hidden()),
        ("a", shown(None)),
    ]);
    let found = |places: &SurfacePlaces, placement: &SurfacePlacement, workspace| {
        let found = places.on(placement, &three, workspace).unwrap();
        let place = |at: glint_surfaces::DisplayPlace| (at.display, at.placement.height.unwrap());
        found.into_iter().map(place).collect::<Vec<_>>()
    };
    let at = |list: &[(&str, u32)]| {
        let own = |(key, height): &(&str, u32)| ((*key).to_owned(), *height);
        list.iter().map(own).collect::<Vec<_>>()
    };
    // `a` is the second monitor and is shown all the same: its own key says so.
    assert_eq!(
        found(&places, &on_all, None),
        at(&[("a", 40), ("b", 60), ("c", 40)])
    );
    assert_eq!(found(&places, &primary, None), at(&[("a", 40), ("b", 60)]));

    places.workspaces = BTreeMap::from([(2, shown(Some(low))), (3, hidden()), (4, shown(None))]);
    assert_eq!(
        found(&places, &primary, Some(2)),
        at(&[("a", 50), ("b", 50)])
    );
    assert!(found(&places, &primary, Some(3)).is_empty());
    for workspace in [None, Some(1), Some(4)] {
        assert_eq!(
            found(&places, &primary, workspace),
            at(&[("a", 40), ("b", 60)])
        );
    }
}

#[test]
fn a_snapshot_that_cannot_be_trusted_places_nothing() {
    let panel = placement("panel", json!({ "anchor": "top", "height": 40 }));
    let places = SurfacePlaces::default();
    let screen = |id| display(id, 0.0, (1920, 1080));
    let nowhere = |topology: &DisplayTopology| places.on(&panel, topology, None).unwrap_err();
    assert_eq!(
        nowhere(&topology(None, Vec::new())),
        LayoutError::NoDisplays
    );
    assert_eq!(
        nowhere(&topology(Some("gone"), vec![screen("a")])),
        LayoutError::NoPrimaryDisplay
    );
    for ids in [["a", "a"], ["", "a"]] {
        let doubtful = topology(Some("a"), ids.map(screen).into());
        assert!(matches!(
            nowhere(&doubtful),
            LayoutError::InvalidDisplay { .. }
        ));
    }
}
