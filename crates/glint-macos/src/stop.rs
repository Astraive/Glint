//! A macOS session asks Glint to stop (COR-010): SIGTERM from the session or service
//! manager, SIGINT from Ctrl+C, SIGHUP when the terminal closes.

use glint_platform::CapabilityError;
use glint_platform::CapabilityErrorCode;

/// Calls `ask` for each such signal, from a thread of its own. The process goes
/// on; it is `ask` that has to stop the core.
///
/// # Errors
///
/// `adapter-failure` when no handler can be installed; `unsupported-platform` on
/// another system.
pub fn watch_session_end(ask: impl Fn() + Send + 'static) -> Result<(), CapabilityError> {
    #[cfg(target_os = "macos")]
    {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        use signal_hook::iterator::Signals;

        let failed = |error: std::io::Error| {
            CapabilityError::new(
                CapabilityErrorCode::AdapterFailure,
                None,
                format!("Glint will not notice when it has to stop: {error}"),
            )
        };
        let mut signals = Signals::new([SIGHUP, SIGINT, SIGTERM]).map_err(failed)?;
        std::thread::Builder::new()
            .name("glint-session".to_owned())
            .spawn(move || signals.forever().for_each(|_| ask()))
            .map_err(failed)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = ask;
        Err(CapabilityError::new(
            CapabilityErrorCode::UnsupportedPlatform,
            None,
            "this is not a macOS session",
        ))
    }
}
