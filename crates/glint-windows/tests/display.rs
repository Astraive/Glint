//! PRF-005 on the real session: every connected display has a stable key. Prints
//! the keys, never what they are made from. A hosted runner has a virtual screen;
//! a real monitor with an EDID is a manual check.

#[cfg(windows)]
#[test]
fn every_connected_monitor_has_a_key_that_stays() {
    use glint_surfaces::display_keys;
    use glint_windows::display_identity;

    let look = || {
        (1..=16)
            .filter_map(|n| display_identity(&format!(r"\\.\DISPLAY{n}")))
            .collect::<Vec<_>>()
    };
    let keys = display_keys(&look());
    println!("monitor keys: {keys:?}");
    assert_eq!(keys, display_keys(&look()));
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len());
}

#[test]
fn a_device_that_is_not_there_has_no_identity() {
    assert_eq!(glint_windows::display_identity(r"\\.\DISPLAY99"), None);
}
