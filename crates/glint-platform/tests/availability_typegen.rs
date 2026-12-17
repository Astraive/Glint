//! Generate public availability types from the provider's actual serde tags.
use std::{fmt::Write, path::Path};

use glint_platform::{Availability, UnavailableKind};

fn typescript() -> String {
    let simple = [
        Availability::Supported,
        Availability::ReadOnly,
        Availability::PermissionRequired,
        Availability::Experimental,
    ];
    let mut output = String::from(
        "// GENERATED FILE - DO NOT EDIT.\n\
         // Source: serde wire tags in crates/glint-platform/src/capabilities.rs.\n\
         // Regenerate: GLINT_UPDATE_AVAILABILITY_TYPES=1 cargo test -p glint-platform --test availability_typegen\n\n\
         export const CAPABILITY_AVAILABILITY_STATES = [\n",
    );
    for value in simple {
        let tag = serde_json::to_value(value).unwrap()["state"].clone();
        assert!(tag.is_string());
        writeln!(output, "  {tag},").unwrap();
    }
    output.push_str("] as const;\n\nexport const CAPABILITY_UNAVAILABLE_KINDS = [\n");
    for value in UnavailableKind::ALL {
        let tag = serde_json::to_value(value).unwrap();
        assert!(tag.is_string());
        writeln!(output, "  {tag},").unwrap();
    }
    let unavailable = Availability::unavailable(UnavailableKind::NotAdvertised, "fixture").unwrap();
    let wire = serde_json::to_value(unavailable).unwrap();
    assert_eq!(wire["reason"]["kind"], "not-advertised");
    assert_eq!(wire["reason"]["detail"], "fixture");
    let tag = &wire["state"];
    assert!(tag.is_string());
    output.push_str(
        "] as const;\n\n\
         export type CapabilityAvailability =\n  \
           | { readonly state: (typeof CAPABILITY_AVAILABILITY_STATES)[number] }\n",
    );
    writeln!(output, "  | {{ readonly state: {tag}; readonly reason: {{ readonly kind: (typeof CAPABILITY_UNAVAILABLE_KINDS)[number]; readonly detail: string }} }};").unwrap();
    output
}

#[test]
fn generated_availability_tags_match_the_rust_wire_contract() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/types/src/availability.ts");
    let expected = typescript();
    if std::env::var_os("GLINT_UPDATE_AVAILABILITY_TYPES").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}
