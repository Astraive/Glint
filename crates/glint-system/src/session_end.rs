//! The signals with which a session or a user ends a program (COR-010).

use std::thread;

use glint_platform::{CapabilityError, CapabilityErrorCode};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

/// Calls `ending` at every SIGTERM, SIGINT and SIGHUP (a terminal that closes),
/// for as long as the process runs, on a thread and not inside a signal handler.
/// The signals end nothing by themselves any more, so `ending` has to.
///
/// # Errors
///
/// `adapter-failure` when the system refuses the handlers or the thread.
pub fn watch(ending: impl Fn() + Send + 'static) -> Result<(), CapabilityError> {
    let failed = |error: std::io::Error| {
        CapabilityError::new(
            CapabilityErrorCode::AdapterFailure,
            None,
            format!("Glint will not notice the end of the session: {error}"),
        )
    };
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP]).map_err(failed)?;
    thread::Builder::new()
        .name("glint-signals".to_owned())
        .spawn(move || signals.forever().for_each(|_| ending()))
        .map_err(failed)?;
    Ok(())
}
