//! An empty WebView2 that is driven over its debugging port: what
//! `tests/visual` takes its pictures with (QA-008). It takes the arguments of a
//! browser, uses `--user-data-dir=FOLDER`, says where the port is as a browser
//! does, and runs until it is ended. Not a host for themes: that is WIN-004.

#[cfg(not(windows))]
fn main() {
    eprintln!("WebView2 exists on Windows only");
    std::process::exit(3);
}

#[cfg(windows)]
fn main() {
    let folder = std::env::args()
        .find_map(|argument| argument.strip_prefix("--user-data-dir=").map(str::to_owned))
        .expect("--user-data-dir=FOLDER");
    webview::run(std::path::Path::new(&folder));
}

#[cfg(windows)]
mod webview {
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use webview2_com::{
        CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    };
    use windows::{
        Win32::{
            Foundation::{E_POINTER, RECT},
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            UI::WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, GetMessageW, MSG, TranslateMessage,
                WINDOW_EX_STYLE, WS_POPUP, WS_VISIBLE,
            },
        },
        core::{Error, HSTRING, PCWSTR, w},
    };

    pub fn run(folder: &Path) {
        // SAFETY: the calls of this function run on this one thread, whose COM
        // apartment they set up first, with valid pointers to live values.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        let options = CoreWebView2EnvironmentOptions::default();
        // SAFETY: as above.
        unsafe {
            options.set_additional_browser_arguments(
                "--remote-debugging-port=0 --remote-allow-origins=*".to_owned(),
            );
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let data = HSTRING::from(folder.as_os_str());
        let (sender, receiver) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            // SAFETY: as above.
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, &options, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |result, environment| {
                result?;
                let _ = sender.send(environment.ok_or_else(|| Error::from(E_POINTER)));
                Ok(())
            }),
        )
        .expect("the WebView2 Runtime is installed");
        let environment = receiver.recv().unwrap().unwrap();

        // SAFETY: as above.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Glint pictures"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                1280,
                720,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let (sender, receiver) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            // SAFETY: as above.
            Box::new(move |handler| unsafe {
                environment
                    .CreateCoreWebView2Controller(window, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |result, controller| {
                result?;
                let _ = sender.send(controller.ok_or_else(|| Error::from(E_POINTER)));
                Ok(())
            }),
        )
        .unwrap();
        let controller: ICoreWebView2Controller = receiver.recv().unwrap().unwrap();
        // SAFETY: as above.
        unsafe {
            controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 720,
            })
        }
        .unwrap();

        // The engine may still be writing where its debugging port is.
        let file = folder.join("EBWebView").join("DevToolsActivePort");
        let started = Instant::now();
        let (port, path) = loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if let Some((port, path)) = text.trim().split_once('\n')
                && path.starts_with("/devtools/browser/")
            {
                break (port.trim().to_owned(), path.to_owned());
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "no debugging port"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        eprintln!("DevTools listening on ws://127.0.0.1:{port}{path}");

        let mut message = MSG::default();
        // SAFETY: as above.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.as_bool() {
            // SAFETY: as above.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }
}
