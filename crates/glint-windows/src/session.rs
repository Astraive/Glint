//! Windows asks Glint to stop (COR-010): Ctrl+C or Ctrl+Break in its console, the
//! console window closing, and the end of the session (logoff, restart, shutdown).

#[cfg(windows)]
mod native {
    use std::sync::{Mutex, PoisonError, mpsc};
    use std::thread;

    use glint_platform::{CapabilityError, CapabilityErrorCode};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassExW,
        WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSEXW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use windows::core::{BOOL, w};

    use crate::system::failure;

    type Ask = Box<dyn Fn() + Send + Sync>;

    struct Handler {
        ask: Ask,
        /// Returns when the core has stopped, or after its limit.
        wait: Ask,
    }

    /// Windows passes no context to either callback, and there is one core per
    /// process.
    static HANDLER: Mutex<Option<std::sync::Arc<Handler>>> = Mutex::new(None);

    /// Asks the core to stop; with `last`, returning ends the process, so this
    /// waits for the core.
    fn stop(last: bool) {
        let handler = HANDLER
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(handler) = handler {
            (handler.ask)();
            if last {
                (handler.wait)();
            }
        }
    }

    pub(super) fn watch(ask: Ask, wait: Ask) -> Result<(), CapabilityError> {
        HANDLER
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(std::sync::Arc::new(Handler { ask, wait }));
        let missing = |error: &dyn std::fmt::Display| {
            failure(
                CapabilityErrorCode::AdapterFailure,
                format!("Glint will not notice the end of the session: {error}"),
            )
        };
        // SAFETY: a plain function of this process, for as long as it runs. It
        // does nothing harmful in a process without a console.
        unsafe { SetConsoleCtrlHandler(Some(console), true) }.map_err(|error| missing(&error))?;
        let (sender, opened) = mpsc::channel();
        thread::Builder::new()
            .name("glint-session".to_owned())
            .spawn(move || {
                let window = open_window();
                let failed = window.is_err();
                let _ = sender.send(window.map(|_| ()));
                if failed {
                    return;
                }
                let mut message = MSG::default();
                // SAFETY: a valid out-pointer. The loop ends with the process.
                while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                    // SAFETY: the message that was just received.
                    unsafe { DispatchMessageW(&message) };
                }
            })
            .map_err(|error| missing(&error))?;
        match opened.recv() {
            Ok(result) => result.map_err(|error| missing(&error)),
            Err(error) => Err(missing(&error)),
        }
    }

    unsafe extern "system" fn console(event: u32) -> BOOL {
        // After these two the process goes on; after all others Windows ends it.
        stop(!matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT));
        true.into()
    }

    /// Windows tells only windows about the end of the session once a program
    /// uses any, and only top-level ones.
    fn open_window() -> windows::core::Result<HWND> {
        // SAFETY: the module of this program, a complete class and a window of it
        // on this thread. A second registration of the class fails and does no
        // harm.
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("GlintSession"),
                ..Default::default()
            };
            RegisterClassExW(&class);
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("GlintSession"),
                w!("Glint"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            // Glint never holds up the end of the session.
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    stop(true);
                }
                LRESULT(0)
            }
            // What `taskkill` without /F sends.
            WM_CLOSE => {
                stop(false);
                LRESULT(0)
            }
            // SAFETY: the arguments of this call.
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }
}

/// Calls `ask` when Windows wants this process to stop, from another thread and
/// possibly several times. Where the process ends once Windows has its answer,
/// `wait` is called next; it returns when the core has stopped.
///
/// # Errors
///
/// `adapter-failure` when Windows cannot tell; `unsupported-platform` on another
/// system.
pub fn watch_session_end(
    ask: impl Fn() + Send + Sync + 'static,
    wait: impl Fn() + Send + Sync + 'static,
) -> Result<(), glint_platform::CapabilityError> {
    #[cfg(windows)]
    {
        native::watch(Box::new(ask), Box::new(wait))
    }
    #[cfg(not(windows))]
    {
        let _ = (ask, wait);
        Err(glint_platform::CapabilityError::new(
            glint_platform::CapabilityErrorCode::UnsupportedPlatform,
            None,
            "only Windows ends a session this way",
        ))
    }
}
