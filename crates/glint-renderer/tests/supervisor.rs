//! RND-004: the rule that keeps a crashing renderer from being started forever.
//! The core and the preview act on it (`glint-core/tests/renderer_crash.rs`,
//! `glint-preview/tests/preview.rs`); time is passed in.

use std::time::{Duration, Instant};

use glint_renderer::{
    FIRST_PAUSE, LONGEST_PAUSE, RecoveryAction, RendererSupervisor, STABLE_AFTER,
};

fn pause(action: RecoveryAction) -> Duration {
    match action {
        RecoveryAction::Restart { after } => after,
        other => panic!("no restart: {other:?}"),
    }
}

#[test]
fn the_fifth_crash_enters_safe_mode_and_nothing_restarts_after_it() {
    let mut supervisor = RendererSupervisor::new(5);
    let mut now = Instant::now();
    let mut pauses = Vec::new();
    for _ in 0..4 {
        let after = pause(supervisor.on_crash("panel", now));
        pauses.push(after);
        now += after;
    }
    assert_eq!(pauses, [1, 2, 4, 8].map(|times| FIRST_PAUSE * times));
    for _ in 0..3 {
        now += Duration::from_secs(1);
        assert_eq!(
            supervisor.on_crash("panel", now),
            RecoveryAction::SafeMode,
            "no restart loop"
        );
    }

    // In safe mode the default surface gets the same patience, then stays closed.
    supervisor.presented(true);
    assert_eq!(supervisor.crashes("panel"), 0);
    for _ in 0..4 {
        pause(supervisor.on_crash("panel", now));
    }
    assert_eq!(
        supervisor.on_crash("panel", now),
        RecoveryAction::StayClosed
    );
}

#[test]
fn surfaces_are_counted_apart_and_a_long_quiet_time_forgives() {
    let mut supervisor = RendererSupervisor::new(3);
    let now = Instant::now();
    pause(supervisor.on_crash("panel", now));
    pause(supervisor.on_crash("panel", now));
    assert_eq!(pause(supervisor.on_crash("dock", now)), FIRST_PAUSE);
    assert_eq!(
        (supervisor.crashes("panel"), supervisor.crashes("dock")),
        (2, 1)
    );

    let later = now + STABLE_AFTER;
    assert_eq!(pause(supervisor.on_crash("panel", later)), FIRST_PAUSE);
    // Just before that it still counts.
    let early = later + STABLE_AFTER - Duration::from_millis(1);
    assert_eq!(pause(supervisor.on_crash("panel", early)), FIRST_PAUSE * 2);
}

#[test]
fn the_pause_has_a_limit_and_so_does_the_setting() {
    let mut patient = RendererSupervisor::new(100);
    let now = Instant::now();
    let longest = (0..99).map(|_| pause(patient.on_crash("panel", now))).max();
    assert_eq!(longest, Some(LONGEST_PAUSE));
    assert_eq!(patient.on_crash("panel", now), RecoveryAction::SafeMode);
    assert_eq!(
        RendererSupervisor::new(0).on_crash("panel", now),
        RecoveryAction::SafeMode
    );
}
