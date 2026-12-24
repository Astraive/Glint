//! The window that shows a preview (MGR-003, Windows only).
//!
//! Theme content is never loaded into the manager's own page (threat model
//! B7.4). A preview has a window of its own without a frame, which lies over the
//! place the Preview page keeps free for it and moves with the manager. It has
//! another label, so no command is allowed for it, another browser process with
//! its own profile, and it goes nowhere but the address of the preview, where
//! `glint-preview` serves its stage with the themes in sandboxed frames.
//!
//! The window is never hidden but moved out of sight, since showing it again
//! would take the keyboard from the page.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glint_preview::{Preview, webview2_arguments};
use serde::Deserialize;
use serde_json::Value;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, State, Url, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};

use crate::bridge::Problem;
use crate::host::{blocking, log, on_offer, refuse_window, with_browser};
use crate::navigation::{Refused, RefusedAction, StageMove, check_stage};

/// The window's label. No capability names it.
pub const LABEL: &str = "preview";

/// Where no monitor is.
const AWAY: i32 = -32_000;

/// A rectangle of the manager's page, in physical pixels.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The preview that is open, and where on the page it is.
#[derive(Default)]
pub struct Shown(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    preview: Option<Arc<Preview>>,
    place: Option<Place>,
    /// The preview's window has the keyboard, as Windows said last.
    keyboard: bool,
}

impl Shown {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn preview(&self) -> Option<Arc<Preview>> {
        self.lock().preview.clone()
    }
}

fn failed(error: tauri::Error) -> Problem {
    Problem::bridge_failed(format!("the preview's window: {error}"))
}

/// Show one or two installed releases, or one and the update of it that is on
/// `offer`, on a simulated desktop of `platform`, in place of the ones before.
/// Answers with what is shown.
#[tauri::command]
pub async fn preview_open<R: Runtime>(
    app: AppHandle<R>,
    themes: Vec<String>,
    offer: Option<u32>,
    platform: String,
) -> Result<Value, Problem> {
    let offered = offer.map(|offer| on_offer(&app, offer)).transpose()?;
    let preview = blocking(&app, move |bridge| {
        bridge.preview(&themes, offered.as_ref(), &platform)
    })
    .await??;
    let state = preview.state();
    let stage = format!("{}#embedded", preview.url())
        .parse()
        .map_err(|error| Problem::bridge_failed(format!("the preview's address: {error}")))?;
    let before = app.state::<Shown>().lock().preview.replace(preview.into());
    show(&app, stage).map_err(failed)?;
    drop(before);
    Ok(state)
}

/// What the preview shows: surfaces and why some are missing, warnings, what was
/// refused; `null` when none is open.
#[tauri::command]
pub async fn preview_state(shown: State<'_, Shown>) -> Result<Option<Value>, Problem> {
    Ok(shown.preview().map(|preview| preview.state()))
}

/// Show or hide a surface, like the shortcut or button that opens a launcher.
#[tauri::command]
pub async fn preview_toggle(shown: State<'_, Shown>, surface: String) -> Result<(), Problem> {
    if let Some(preview) = shown.preview() {
        preview.toggle(surface);
    }
    Ok(())
}

/// Where the page wants the preview, or `null` for out of sight.
#[tauri::command]
pub async fn preview_place<R: Runtime>(
    app: AppHandle<R>,
    place: Option<Place>,
) -> Result<(), Problem> {
    app.state::<Shown>().lock().place = place;
    arrange(&app).map_err(failed)
}

/// Give the keyboard to the preview. F6 there gives it back.
#[tauri::command]
pub async fn preview_focus<R: Runtime>(app: AppHandle<R>) -> Result<(), Problem> {
    match app.get_webview_window(LABEL) {
        Some(window) => window.set_focus().map_err(failed),
        None => Ok(()),
    }
}

/// End the preview.
#[tauri::command]
pub async fn preview_close<R: Runtime>(app: AppHandle<R>) -> Result<(), Problem> {
    close(&app);
    Ok(())
}

/// The manager's window moved, or it closes: the preview goes with it.
pub fn follow<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = arrange(app) {
        eprintln!("glint-desktop: the preview's window: {error}");
    }
}

/// End the preview and its window.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    let preview = std::mem::take(&mut *app.state::<Shown>().lock()).preview;
    if let Some(window) = app.get_webview_window(LABEL)
        && let Err(error) = window.destroy()
    {
        eprintln!("glint-desktop: the preview's window: {error}");
    }
    drop(preview);
}

fn arrange<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let (Some(manager), Some(window)) = (
        app.get_webview_window("main"),
        app.get_webview_window(LABEL),
    ) else {
        return Ok(());
    };
    let place = app.state::<Shown>().lock().place;
    let Some(place) = place else {
        return window.set_position(PhysicalPosition::new(AWAY, AWAY));
    };
    let corner = manager.inner_position()?;
    window.set_size(PhysicalSize::new(
        place.width.round() as u32,
        place.height.round() as u32,
    ))?;
    window.set_position(PhysicalPosition::new(
        corner.x + place.x.round() as i32,
        corner.y + place.y.round() as i32,
    ))
}

/// Load `stage` into the preview's window, which is made when there is none.
fn show<R: Runtime>(app: &AppHandle<R>, stage: Url) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return window.navigate(stage);
    }
    let Some(manager) = app.get_webview_window("main") else {
        return Ok(());
    };
    let folder = app.path().app_local_data_dir()?.join("preview");
    let away = f64::from(AWAY);
    let (stay, back) = (app.clone(), manager.clone());
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(stage))
        .title("Glint preview")
        .parent(&manager)?
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .position(away, away)
        .incognito(true)
        .on_navigation(move |url| {
            let stage = stay.state::<Shown>().preview();
            match check_stage(stage.as_deref().map(Preview::url), url.as_str()) {
                StageMove::Stay => true,
                StageMove::Leave => {
                    // Taking the focus goes past Windows' own guard, so nothing
                    // in a preview may cause it from behind another application.
                    if stay.state::<Shown>().lock().keyboard {
                        let _ = back.set_focus();
                    }
                    false
                }
                StageMove::Refused => {
                    log(&Refused::new(
                        RefusedAction::Navigation,
                        url.scheme(),
                        url.host_str(),
                        url.port(),
                    ));
                    false
                }
            }
        })
        .on_new_window(|url, _| refuse_window(&url));
    let window = with_browser(builder, 1, &webview2_arguments(), Some(folder)).build()?;
    let shown = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(focused) => shown.state::<Shown>().lock().keyboard = *focused,
        // It ends with the page that shows it, not by itself.
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = manager.set_focus();
        }
        _ => {}
    });
    arrange(app)
}
