//! Offline import and activation through a running core, then without one.

use glint_tests::process::Core;
use glint_tests::{Sandbox, installable_theme};

#[test]
fn a_theme_activated_through_the_core_is_still_active_after_it_stops() {
    let sandbox = Sandbox::new();
    let core = Core::start(&sandbox);

    let theme = installable_theme();
    let imported = sandbox.glint(&["theme", "import", theme.to_str().unwrap()]);
    assert_eq!(imported["data"]["route"], "daemon");
    let digest = &imported["data"]["package"]["digest"];
    let used = sandbox.glint(&["theme", "use", "dev.example.installable"]);
    assert_eq!(used["data"]["route"], "daemon");
    assert_eq!(&used["data"]["active"]["digest"], digest);

    core.stop();

    let list = sandbox.glint(&["theme", "list"]);
    assert_eq!(list["data"]["route"], "offline");
    assert_eq!(&list["data"]["active"]["digest"], digest);

    // Recovery needs neither a core nor the imported theme.
    let safe = sandbox.glint(&["safe-mode"]);
    assert_eq!(safe["data"]["safeMode"], true);

    sandbox.assert_contained();
}
