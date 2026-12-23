//! System-wide key combinations that work whatever a theme does: one switches
//! Glint's surfaces off and on (SRF-005), one goes back to the default theme
//! (WIN-013). Windows delivers them to a thread of the core, which neither a
//! hung renderer nor a hung application holds up.

/// Ctrl+Alt+Shift and a letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyCombination {
    /// How people read it.
    pub name: &'static str,
    /// What it does, for a message that it is missing.
    purpose: &'static str,
    #[cfg_attr(not(windows), allow(dead_code))]
    letter: u8,
}

impl std::fmt::Display for KeyCombination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

/// Switches the surfaces off and on.
pub const PANIC_SHORTCUT: KeyCombination = KeyCombination {
    name: "Ctrl+Alt+Shift+G",
    purpose: "emergency shortcut",
    letter: b'G',
};

/// Turns safe mode on.
pub const RECOVERY_SHORTCUT: KeyCombination = KeyCombination {
    name: "Ctrl+Alt+Shift+R",
    purpose: "recovery shortcut",
    letter: b'R',
};

/// The registered shortcut. Dropping it gives the combination back.
#[derive(Debug)]
pub struct GlobalShortcut {
    #[cfg(windows)]
    thread: u32,
    #[cfg(windows)]
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(not(windows))]
impl GlobalShortcut {
    /// # Errors
    ///
    /// Always `unsupported-platform`: the other systems have no provider yet.
    pub fn register(
        combination: KeyCombination,
        _pressed: impl Fn() + Send + 'static,
    ) -> Result<Self, glint_platform::CapabilityError> {
        Err(glint_platform::CapabilityError::new(
            glint_platform::CapabilityErrorCode::UnsupportedPlatform,
            None,
            format!("the {} exists on Windows only so far", combination.purpose),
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

    use super::{GlobalShortcut, KeyCombination};

    const ID: i32 = 1;

    impl GlobalShortcut {
        /// Registers the shortcut for this session. `pressed` runs on a thread
        /// of its own.
        ///
        /// # Errors
        ///
        /// `conflict` when another program has the combination, otherwise
        /// `adapter-failure`.
        pub fn register(
            combination: KeyCombination,
            pressed: impl Fn() + Send + 'static,
        ) -> Result<Self, CapabilityError> {
            let failure = |code, why: &dyn std::fmt::Display| {
                let message = format!("no {}: {why}", combination.purpose);
                CapabilityError::new(code, None, message)
            };
            let (sender, registered) = mpsc::channel();
            let worker = thread::Builder::new()
                .name("glint-shortcut".to_owned())
                .spawn(move || {
                    let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
                    // SAFETY: a shortcut of this thread, released below on the
                    // same thread.
                    let result =
                        unsafe { RegisterHotKey(None, ID, keys, u32::from(combination.letter)) };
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
                        &format!("another program uses {combination}"),
                    ))
                }
                Ok(Err(error)) => Err(failure(CapabilityErrorCode::AdapterFailure, &error)),
                Err(error) => Err(failure(CapabilityErrorCode::AdapterFailure, &error)),
            }
        }
    }

    impl Drop for GlobalShortcut {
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
