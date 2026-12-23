//! RND-004: a page that keeps crashing is restarted with growing waits, and the
//! fifth crash ends that.

use std::time::{Duration, Instant};

use glint_renderer::{
    CRASH_LIMIT, CRASH_WINDOW, FIRST_BACKOFF, RecoveryAction, RendererSupervisor,
};

#[test]
fn the_fifth_crash_ends_the_restarts() {
    let mut supervisor = RendererSupervisor::new();
    let start = Instant::now();
    for (at, factor) in [1, 2, 4, 8].into_iter().enumerate() {
        let now = start + Duration::from_secs(at as u64);
        assert_eq!(
            supervisor.on_crash("panel", false, now),
            RecoveryAction::Restart {
                after: FIRST_BACKOFF * factor
            }
        );
    }
    assert_eq!(CRASH_LIMIT, 5);
    let now = start + Duration::from_secs(5);
    assert_eq!(
        supervisor.on_crash("panel", false, now),
        RecoveryAction::SafeMode
    );
    // Whoever asks again does not get a restart.
    assert_eq!(
        supervisor.on_crash("panel", false, now),
        RecoveryAction::SafeMode
    );
    // Another surface has its own count.
    assert!(matches!(
        supervisor.on_crash("launcher", false, now),
        RecoveryAction::Restart { .. }
    ));
    // Safe mode shows another release there.
    supervisor.forget("panel");
    assert!(matches!(
        supervisor.on_crash("panel", true, now),
        RecoveryAction::Restart { .. }
    ));
}

#[test]
fn the_default_theme_has_nothing_to_fall_back_to() {
    let mut supervisor = RendererSupervisor::new();
    let now = Instant::now();
    for _ in 1..CRASH_LIMIT {
        assert!(matches!(
            supervisor.on_crash("panel", true, now),
            RecoveryAction::Restart { .. }
        ));
    }
    assert_eq!(
        supervisor.on_crash("panel", true, now),
        RecoveryAction::GiveUp
    );
}

#[test]
fn a_page_that_ran_well_starts_from_zero() {
    let mut supervisor = RendererSupervisor::new();
    let mut now = Instant::now();
    for _ in 0..3 * CRASH_LIMIT {
        assert_eq!(
            supervisor.on_crash("panel", false, now),
            RecoveryAction::Restart {
                after: FIRST_BACKOFF
            }
        );
        now += CRASH_WINDOW;
    }
}
