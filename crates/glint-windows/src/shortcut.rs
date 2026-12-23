//! The emergency shortcut (SRF-005): one system-wide key combination that
//! switches Glint's surfaces off and on, whatever a theme does.

/// The combination, as people read it.
pub const PANIC_SHORTCUT: &str = "Ctrl+Alt+Shift+G";

/// The registered shortcut. Dropping it gives the combination back.
#[derive(Debug)]
pub struct PanicShortcut {
    #[cfg(windows)]
    thread: u32,
    #[cfg(windows)]
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(not(windows))]
impl PanicShortcut {
    /// # Errors
    ///
    /// Always `unsupported-platform`: the other systems have no provider yet.
    pub fn register(
        _pressed: impl Fn() + Send + 'static,
    ) -> Result<Self, glint_platform::CapabilityError> {
        Err(glint_platform::CapabilityError::new(
            glint_platform::CapabilityErrorCode::UnsupportedPlatform,
            None,
            "the emergency shortcut exists on Windows only so far",
        ))
    }
}

#[cfg(windows)]
mod native {
    use std::sync::mpsc;
    use std::thread;

    use glint_platform::{CapabilityError, CapabilityErrorCode};
    use windows::Win32::{
        Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
            },
            WindowsAndMessaging::{GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT},
        },
    };
    use windows::core::HRESULT;

    use super::{PANIC_SHORTCUT, PanicShortcut};

    const ID: i32 = 1;

    impl PanicShortcut {
        /// Registers the shortcut for this session. `pressed` runs on a thread
        /// of its own.
        ///
        /// # Errors
        ///
        /// `conflict` when another program has the combination, otherwise
        /// `adapter-failure`.
        pub fn register(pressed: impl Fn() + Send + 'static) -> Result<Self, CapabilityError> {
            let (sender, registered) = mpsc::channel();
            let worker = thread::Builder::new()
                .name("glint-panic-shortcut".to_owned())
                .spawn(move || {
                    let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
                    // SAFETY: a shortcut of this thread, released below on the
                    // same thread.
                    let result = unsafe { RegisterHotKey(None, ID, keys, u32::from(b'G')) };
                    let failed = result.is_err();
                    // SAFETY: only reads the ID of this thread.
                    let _ = sender.send(result.map(|()| unsafe { GetCurrentThreadId() }));
                    if failed {
                        return;
                    }
                    let mut message = MSG::default();
                    // SAFETY: a valid out-pointer; 0 is WM_QUIT and -1 an error.
                    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                        if message.message == WM_HOTKEY {
                            pressed();
                        }
                    }
                    // SAFETY: registered above on this thread.
                    let _ = unsafe { UnregisterHotKey(None, ID) };
                })
                .map_err(|error| failure(CapabilityErrorCode::AdapterFailure, &error))?;
            match registered.recv() {
                Ok(Ok(thread)) => Ok(Self {
                    thread,
                    worker: Some(worker),
                }),
                Ok(Err(error))
                    if error.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0) =>
                {
                    Err(failure(
                        CapabilityErrorCode::Conflict,
                        &format!("another program uses {PANIC_SHORTCUT}"),
                    ))
                }
                Ok(Err(error)) => Err(failure(CapabilityErrorCode::AdapterFailure, &error)),
                Err(error) => Err(failure(CapabilityErrorCode::AdapterFailure, &error)),
            }
        }
    }

    fn failure(code: CapabilityErrorCode, why: &dyn std::fmt::Display) -> CapabilityError {
        CapabilityError::new(code, None, format!("no emergency shortcut: {why}"))
    }

    impl Drop for PanicShortcut {
        fn drop(&mut self) {
            // SAFETY: the thread runs a message loop until this arrives.
            let posted =
                unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok();
            if let Some(worker) = self.worker.take()
                && posted
            {
                let _ = worker.join();
            }
        }
    }
}
