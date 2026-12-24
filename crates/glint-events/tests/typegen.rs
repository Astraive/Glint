//! Generate the SDK projection of the portable event model, not the IPC wire.
use std::{fmt::Write, path::Path};

use glint_events::{Battery, Brightness, SystemEvent, Volume, Workspaces};

fn typescript() -> String {
    let readings = [
        SystemEvent::Volume(Volume::new(0, false).unwrap()),
        SystemEvent::Battery(Battery::new(0, false).unwrap()),
        SystemEvent::Brightness(Brightness::new(0).unwrap()),
        SystemEvent::Clock { unix_seconds: 0 },
        SystemEvent::Network { online: false },
        SystemEvent::Workspaces(Workspaces::new(1, 1).unwrap()),
    ];
    let variants: Vec<_> = readings
        .into_iter()
        .map(|event| match event {
            SystemEvent::Volume(_) => ("audio", "percent: number; readonly muted: boolean"),
            SystemEvent::Battery(_) => ("battery", "percent: number; readonly charging: boolean"),
            SystemEvent::Brightness(_) => ("brightness", "percent: number"),
            SystemEvent::Clock { unix_seconds: _ } => ("clock", "unixSeconds: number"),
            SystemEvent::Network { online: _ } => ("network", "online: boolean"),
            SystemEvent::Workspaces(_) => ("workspaces", "active: number; readonly count: number"),
        })
        .collect();

    let mut ts = String::from(
        "// GENERATED FILE - DO NOT EDIT.\n\
         // Source: crates/glint-events/src/model.rs (provider events, COR-004).\n\
         // Regenerate: GLINT_UPDATE_EVENT_TYPES=1 cargo test -p glint-events --test typegen\n\n\
         export const EVENT_TOPICS = [\n",
    );
    for (topic, _) in &variants {
        writeln!(ts, "  \"{topic}\",").unwrap();
    }
    ts.push_str(
        "] as const;\n\
         export type EventTopic = (typeof EVENT_TOPICS)[number];\n\n\
         /** Normalized SDK topic projections. No native identifiers. */\n\
         export type EventReading =\n",
    );
    for (index, (topic, fields)) in variants.iter().enumerate() {
        let end = if index + 1 == variants.len() { ";" } else { "" };
        writeln!(
            ts,
            "  | {{ readonly topic: \"{topic}\"; readonly {fields} }}{end}"
        )
        .unwrap();
    }
    ts.push_str(
        "\n/** COR-004 watermark and latest reading per observed topic. */\n\
         export interface EventSnapshot {\n  \
           readonly sequence: number;\n  \
           readonly values: readonly EventReading[];\n\
         }\n\n\
         export type EventDelivery =\n  \
           | { readonly type: \"snapshot\"; readonly snapshot: EventSnapshot }\n  \
           | { readonly type: \"update\"; readonly sequence: number; readonly event: EventReading };\n",
    );
    ts
}

#[test]
fn typescript_matches_the_portable_event_model() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/types/src/events.ts");
    let expected = typescript();
    if std::env::var_os("GLINT_UPDATE_EVENT_TYPES").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}
