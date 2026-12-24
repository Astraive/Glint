//! The Tauri window and its command set (Windows only).
//!
//! The commands in [`crate::commands`] exist and no others. Each is
//! allow-listed for the `main` window in `capabilities/main.json` through the
//! app manifest in `build.rs`; no Tauri core plugin permission is granted, so
//! files dropped on the window reach the page through a channel and not
//! through Tauri's events. IPC calls block, so each command runs on a
//! blocking worker, never on the UI thread.
//!
//! [`configure`] and [`open_window`] are generic over the runtime: the tests
//! call the same commands and capability file on Tauri's mock runtime
//! (MGR-012).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Mutex, MutexGuard, PoisonError};

use glint_ipc::{
    ApplyRecoveryReply, PackageInfo, ProfileChangeReply, ProfileInspectReply, ProfileListReply,
    ThemeActivationReply, ThemeExportReply, ThemeImportReply, ThemeListReply, ThemeRemoveReply,
    ThemeReviewReply, ThemeUpdateReply, UpdateApproval,
};
use glint_surfaces::{DisplayIdentity, display_keys};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeBody, Request, Response};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, DragDropEvent, Manager, RunEvent, Runtime, State, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tempfile::TempDir;

use crate::bridge::{
    Bridge, DaemonStatus, Monitor, PingResult, Problem, SavedReport, SystemReport,
};
use crate::discover::{DiscoverMode, Discovered};
use crate::files::{FileEvent, Offer, Offers, private_folder};
use crate::navigation::{Refused, RefusedAction, check_navigation};
use crate::preview_window::{self, Shown};
use crate::sources::{Download, Looked, SourceFound, UpdateLook, disclose, import_origin};

/// The request header that names the file `offer_file` brings.
pub const FILE_NAME_HEADER: &str = "glint-file-name";

/// The files on offer and the page that listens for them.
#[derive(Default)]
pub struct Files(Mutex<FilesInner>);

#[derive(Default)]
struct FilesInner {
    offers: Offers,
    page: Option<Channel<FileEvent>>,
    /// What happened before the page listened.
    waiting: Vec<FileEvent>,
}

impl Files {
    /// With the file the manager was opened with, if there was one.
    pub fn new(first: Option<PathBuf>) -> Self {
        let files = Self::default();
        if let Some(path) = first {
            files.offer([std::path::absolute(&path).unwrap_or(path)]);
        }
        files
    }

    fn lock(&self) -> MutexGuard<'_, FilesInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn offer(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut inner = self.lock();
        let files = inner.offers.add(paths);
        inner.tell(FileEvent::Offered { files });
    }

    /// Tell `page` what happens to files from now on, after what it missed.
    pub fn watch(&self, page: Channel<FileEvent>) {
        let mut inner = self.lock();
        for event in std::mem::take(&mut inner.waiting) {
            let _ = page.send(event);
        }
        inner.page = Some(page);
    }

    /// Forget every file on offer. The process ends without dropping its
    /// state, so [`run`] calls this first or the copies would stay behind.
    pub fn clear(&self) {
        self.lock().offers.clear();
    }

    /// Pass on what the user drags over the window.
    pub fn on_drag(&self, event: &DragDropEvent) {
        match event {
            DragDropEvent::Enter { paths, .. } if !paths.is_empty() => {
                self.lock().tell(FileEvent::Over);
            }
            DragDropEvent::Drop { paths, .. } if !paths.is_empty() => {
                self.offer(paths.iter().cloned());
            }
            DragDropEvent::Leave => self.lock().tell(FileEvent::Left),
            _ => {}
        }
    }
}

impl FilesInner {
    fn tell(&mut self, event: FileEvent) {
        match &self.page {
            // A page that is gone needs no news.
            Some(page) => drop(page.send(event)),
            None => self.waiting.push(event),
        }
    }
}

/// Run `work` with the bridge on a blocking worker.
pub(crate) async fn blocking<R: Runtime, T: Send + 'static>(
    app: &AppHandle<R>,
    work: impl FnOnce(&Bridge) -> T + Send + 'static,
) -> Result<T, Problem> {
    let bridge = app.state::<Bridge>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&bridge))
        .await
        .map_err(|error| Problem::bridge_failed(error.to_string()))
}

/// `get-status` and `get-snapshot` from the core, or why not.
#[tauri::command]
async fn daemon_status<R: Runtime>(app: AppHandle<R>) -> DaemonStatus {
    blocking(&app, Bridge::status)
        .await
        .unwrap_or_else(|problem| DaemonStatus::Unreachable { problem })
}

/// `ping` the core, or why not.
#[tauri::command]
async fn daemon_ping<R: Runtime>(app: AppHandle<R>) -> PingResult {
    blocking(&app, Bridge::ping)
        .await
        .unwrap_or_else(|problem| PingResult::Unreachable { problem })
}

/// Tell this page about files dropped on the window or opened with it, from
/// the ones that waited for a page on.
#[tauri::command]
fn watch_files(files: State<'_, Files>, events: Channel<FileEvent>) {
    files.watch(events);
}

/// Put a file on offer that the user chose in the page's file dialog. The
/// request body is its content; the header [`FILE_NAME_HEADER`] is its name.
#[tauri::command]
async fn offer_file(files: State<'_, Files>, request: Request<'_>) -> Result<Offer, Problem> {
    let InvokeBody::Raw(content) = request.body() else {
        return Err(Problem::bridge_failed("a chosen file needs its content"));
    };
    let name = request
        .headers()
        .get(FILE_NAME_HEADER)
        .and_then(|name| name.to_str().ok())
        .unwrap_or("theme.glint");
    files.lock().offers.add_content(name, content)
}

/// The user does not want a file on offer; its copy is deleted.
#[tauri::command]
fn forget_file(files: State<'_, Files>, offer: u32) {
    files.lock().offers.remove(offer);
}

/// Every installed release and the active profile.
#[tauri::command]
async fn theme_list<R: Runtime>(app: AppHandle<R>) -> Result<ThemeListReply, Problem> {
    blocking(&app, Bridge::themes).await?
}

/// What a file on offer, or an installed release, is and asks for.
#[tauri::command]
async fn theme_review<R: Runtime>(
    app: AppHandle<R>,
    offer: Option<u32>,
    digest: Option<String>,
) -> Result<ThemeReviewReply, Problem> {
    match (offer, digest) {
        (Some(offer), None) => {
            let (path, download) = app.state::<Files>().lock().offers.file(offer)?;
            let review = blocking(&app, move |bridge| bridge.review_file(&path)).await??;
            Ok(match download {
                Some(download) => disclose(review, &download.origin),
                None => review,
            })
        }
        (None, Some(digest)) => {
            blocking(&app, move |bridge| bridge.review_installed(&digest)).await?
        }
        _ => Err(Problem::bridge_failed("review an offer or a release")),
    }
}

/// Install a file on offer, if it still is the package with this digest.
#[tauri::command]
async fn theme_import<R: Runtime>(
    app: AppHandle<R>,
    offer: u32,
    digest: String,
) -> Result<ThemeImportReply, Problem> {
    let (path, download) = app.state::<Files>().lock().offers.file(offer)?;
    let origin = download.map(|download| import_origin(&download.origin));
    let imported = blocking(&app, move |bridge| bridge.import(&path, digest, origin)).await??;
    app.state::<Files>().lock().offers.remove(offer);
    Ok(imported)
}

/// Make an installed release the active theme.
#[tauri::command]
async fn theme_use<R: Runtime>(
    app: AppHandle<R>,
    digest: String,
) -> Result<ThemeActivationReply, Problem> {
    blocking(&app, move |bridge| bridge.use_theme(digest)).await?
}

/// Keep an installed release, or stop keeping it.
#[tauri::command]
async fn theme_pin<R: Runtime>(
    app: AppHandle<R>,
    digest: String,
    pinned: bool,
) -> Result<PackageInfo, Problem> {
    blocking(&app, move |bridge| bridge.pin(digest, pinned)).await?
}

/// Remove an installed release; with `fallback` also one that profiles use.
#[tauri::command]
async fn theme_remove<R: Runtime>(
    app: AppHandle<R>,
    digest: String,
    fallback: bool,
) -> Result<ThemeRemoveReply, Problem> {
    blocking(&app, move |bridge| bridge.remove(digest, fallback)).await?
}

/// Export an installed release into the user's downloads folder.
#[tauri::command]
async fn theme_export<R: Runtime>(
    app: AppHandle<R>,
    digest: String,
) -> Result<ThemeExportReply, Problem> {
    let folder = downloads(&app)?;
    blocking(&app, move |bridge| bridge.export(digest, &folder)).await?
}

/// Activate the theme that was active before.
#[tauri::command]
async fn theme_revert<R: Runtime>(app: AppHandle<R>) -> Result<ThemeActivationReply, Problem> {
    blocking(&app, Bridge::revert).await?
}

/// Activate the bundled default theme in the safe-mode profile.
#[tauri::command]
async fn safe_mode<R: Runtime>(app: AppHandle<R>) -> Result<ThemeActivationReply, Problem> {
    blocking(&app, Bridge::safe_mode).await?
}

/// Undo a theme change that was interrupted.
#[tauri::command]
async fn recover_apply<R: Runtime>(app: AppHandle<R>) -> Result<ApplyRecoveryReply, Problem> {
    blocking(&app, Bridge::recover).await?
}

/// Every stored profile.
#[tauri::command]
async fn profile_list<R: Runtime>(app: AppHandle<R>) -> Result<ProfileListReply, Problem> {
    blocking(&app, Bridge::profiles).await?
}

/// Create a profile with an installed release as its base theme.
#[tauri::command]
async fn profile_create<R: Runtime>(
    app: AppHandle<R>,
    profile: String,
    theme: String,
) -> Result<ProfileChangeReply, Problem> {
    blocking(&app, move |bridge| bridge.create_profile(profile, theme)).await?
}

/// Take one surface of a profile from another release, or from the profile's
/// base theme again.
#[tauri::command]
async fn profile_set_surface<R: Runtime>(
    app: AppHandle<R>,
    profile: String,
    surface: String,
    theme: Option<String>,
) -> Result<ProfileChangeReply, Problem> {
    blocking(&app, move |bridge| {
        bridge.set_surface(profile, surface, theme)
    })
    .await?
}

/// Activate a stored profile.
#[tauri::command]
async fn profile_use<R: Runtime>(
    app: AppHandle<R>,
    profile: String,
) -> Result<ThemeActivationReply, Problem> {
    blocking(&app, move |bridge| bridge.use_profile(profile)).await?
}

/// What a profile gives on this computer, as it is stored or as it was edited.
#[tauri::command]
async fn profile_inspect<R: Runtime>(
    app: AppHandle<R>,
    profile: String,
    document: Option<Value>,
) -> Result<ProfileInspectReply, Problem> {
    blocking(&app, move |bridge| {
        bridge.inspect_profile(profile, document)
    })
    .await?
}

/// Replace a stored profile, if it still has the revision that was edited.
#[tauri::command]
async fn profile_save<R: Runtime>(
    app: AppHandle<R>,
    revision: u64,
    document: Value,
) -> Result<ProfileChangeReply, Problem> {
    blocking(&app, move |bridge| bridge.save_profile(revision, document)).await?
}

/// What the configured registries list, from this computer or the network.
#[tauri::command]
async fn discover_list<R: Runtime>(
    app: AppHandle<R>,
    mode: DiscoverMode,
) -> Result<Discovered, Problem> {
    blocking(&app, move |bridge| bridge.discover(mode)).await?
}

/// The preview image of one listed theme, as bytes.
#[tauri::command]
async fn discover_preview<R: Runtime>(
    app: AppHandle<R>,
    registry: String,
    id: String,
    version: String,
) -> Result<Response, Problem> {
    let image = blocking(&app, move |bridge| {
        bridge.registry_image(&registry, &id, &version)
    })
    .await??;
    Ok(Response::new(image))
}

/// Download one listed theme and put it on offer. Nothing is installed.
#[tauri::command]
async fn discover_get<R: Runtime>(
    app: AppHandle<R>,
    registry: String,
    id: String,
    version: String,
) -> Result<Offer, Problem> {
    downloaded(&app, move |bridge, folder| {
        bridge.download(&registry, &id, &version, folder)
    })
    .await
}

/// Put what `get` downloads into a private folder on offer.
async fn downloaded<R: Runtime>(
    app: &AppHandle<R>,
    get: impl FnOnce(&Bridge, &Path) -> Result<Download, Problem> + Send + 'static,
) -> Result<Offer, Problem> {
    let folder = private_folder()?;
    let (file, folder) = blocking(app, move |bridge| {
        get(bridge, folder.path()).map(|file| (file, folder))
    })
    .await??;
    Ok(offer_download(app, file, folder))
}

fn offer_download<R: Runtime>(app: &AppHandle<R>, file: Download, folder: TempDir) -> Offer {
    let files = app.state::<Files>();
    let mut files = files.lock();
    files.offers.add_download(file, folder)
}

/// What is at an address the user typed. Downloads no theme.
#[tauri::command]
async fn source_look<R: Runtime>(
    app: AppHandle<R>,
    address: String,
) -> Result<SourceFound, Problem> {
    blocking(&app, move |bridge| bridge.look_at(&address)).await?
}

/// Download the theme at that address and put it on offer. Nothing is
/// installed.
#[tauri::command]
async fn source_get<R: Runtime>(app: AppHandle<R>, address: String) -> Result<Offer, Problem> {
    downloaded(&app, move |bridge, folder| {
        bridge.download_from(&address, folder)
    })
    .await
}

/// Add the registry at that address to `config.toml`.
#[tauri::command]
async fn registry_add<R: Runtime>(
    app: AppHandle<R>,
    name: String,
    address: String,
) -> Result<(), Problem> {
    blocking(&app, move |bridge| bridge.add_registry(&name, &address)).await?
}

/// Ask the source of an installed release for a newer version. One is put on
/// offer, with what it would change.
#[tauri::command]
async fn theme_update_look<R: Runtime>(
    app: AppHandle<R>,
    digest: String,
) -> Result<UpdateLook, Problem> {
    let folder = private_folder()?;
    let (looked, folder) = blocking(&app, move |bridge| {
        bridge
            .look_for_update(&digest, folder.path())
            .map(|looked| (looked, folder))
    })
    .await??;
    Ok(match looked {
        Looked::Nothing(look) => look,
        Looked::Newer((file, update)) => UpdateLook::Available {
            offer: offer_download(&app, file, folder),
            update,
        },
    })
}

/// Move the profiles from an installed release to the one on offer, or without
/// an offer back to the one before it. Without an approval this only says what
/// that would change.
#[tauri::command]
async fn theme_update<R: Runtime>(
    app: AppHandle<R>,
    digest: String,
    offer: Option<u32>,
    approval: Option<UpdateApproval>,
) -> Result<ThemeUpdateReply, Problem> {
    let to = offer.map(|offer| on_offer(&app, offer)).transpose()?;
    let done = approval.is_some();
    let reply = blocking(&app, move |bridge| {
        bridge.update(&digest, to.as_ref(), approval)
    })
    .await??;
    if let (true, Some(offer)) = (done, offer) {
        app.state::<Files>().lock().offers.remove(offer);
    }
    Ok(reply)
}

/// The downloaded file behind an offer.
pub(crate) fn on_offer<R: Runtime>(app: &AppHandle<R>, offer: u32) -> Result<Download, Problem> {
    let (_, download) = app.state::<Files>().lock().offers.file(offer)?;
    download.ok_or_else(|| Problem::bridge_failed("the file was not downloaded"))
}

/// Ask the core to stop. Glint's surfaces close with it; the desktop itself
/// was never changed.
#[tauri::command]
async fn core_stop<R: Runtime>(app: AppHandle<R>) -> Result<bool, Problem> {
    blocking(&app, Bridge::stop_core).await?
}

/// The monitors this window can be moved to.
fn monitors<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<Vec<Monitor>> {
    let place = |monitor: &tauri::window::Monitor| *monitor.position();
    let primary = window.primary_monitor()?.as_ref().map(place);
    let connected = window.available_monitors()?;
    let keys = monitor_keys(connected.iter().map(|monitor| monitor.name()));
    Ok(connected
        .iter()
        .zip(keys)
        .map(|(monitor, key)| {
            let area = monitor.work_area();
            let inset = |at: i32, from: i32| u32::try_from(at - from).unwrap_or(0);
            Monitor {
                width: monitor.size().width,
                height: monitor.size().height,
                scale: monitor.scale_factor(),
                work: [
                    inset(area.position.x, monitor.position().x),
                    inset(area.position.y, monitor.position().y),
                    area.size.width,
                    area.size.height,
                ],
                primary: Some(place(monitor)) == primary,
                key,
            }
        })
        .collect())
}

/// The profile key of each monitor, by the name the system gives its device;
/// none where one of them cannot be told.
fn monitor_keys<'a>(devices: impl Iterator<Item = Option<&'a String>>) -> Vec<Option<String>> {
    let identities: Vec<Option<DisplayIdentity>> = devices
        .map(|device| glint_windows::display_identity(device?))
        .collect();
    let count = identities.len();
    match identities.into_iter().collect::<Option<Vec<_>>>() {
        Some(identities) => display_keys(&identities).into_iter().map(Some).collect(),
        None => vec![None; count],
    }
}

/// `glint doctor` for the page: the redacted report, the cache and the
/// monitors. Made only when a page that shows it asks; nothing is sent.
#[tauri::command]
async fn system_report<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
) -> Result<SystemReport, Problem> {
    let monitors = monitors(&window).ok();
    blocking(&app, move |bridge| bridge.system_report(monitors)).await
}

/// Save the redacted report into the user's downloads folder.
#[tauri::command]
async fn save_report<R: Runtime>(app: AppHandle<R>) -> Result<SavedReport, Problem> {
    let folder = downloads(&app)?;
    blocking(&app, move |bridge| bridge.save_report(&folder)).await?
}

/// Where exports and reports go. The page cannot choose another place.
fn downloads<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, Problem> {
    app.path().download_dir().map_err(|error| {
        Problem::bridge_failed(format!("no downloads folder to write to: {error}"))
    })
}

/// The manager's state and commands on `builder`.
pub fn configure<R: Runtime>(
    builder: tauri::Builder<R>,
    bridge: Bridge,
    first: Option<PathBuf>,
) -> tauri::Builder<R> {
    builder
        .manage(bridge)
        .manage(Files::new(first))
        .manage(Shown::default())
        .invoke_handler(tauri::generate_handler![
            daemon_status,
            daemon_ping,
            watch_files,
            offer_file,
            forget_file,
            theme_list,
            theme_review,
            theme_import,
            theme_use,
            theme_pin,
            theme_remove,
            theme_export,
            theme_revert,
            theme_update_look,
            theme_update,
            safe_mode,
            recover_apply,
            profile_list,
            profile_create,
            profile_set_surface,
            profile_use,
            profile_inspect,
            profile_save,
            discover_list,
            discover_preview,
            discover_get,
            source_look,
            source_get,
            registry_add,
            core_stop,
            system_report,
            save_report,
            preview_window::preview_open,
            preview_window::preview_state,
            preview_window::preview_toggle,
            preview_window::preview_place,
            preview_window::preview_focus,
            preview_window::preview_close,
        ])
}

/// The configuration, capabilities and embedded UI this app ships with.
#[cfg(not(glint_desktop_no_ui))]
pub fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// Whether the window may show `url`; what it may not show is logged.
fn may_navigate(url: &Url) -> bool {
    match check_navigation(url.scheme(), url.host_str(), url.port()) {
        Ok(()) => true,
        Err(refused) => {
            log(&refused);
            false
        }
    }
}

/// No page gets a second window, and none can hand an address to the system
/// browser: the manager has no command for it.
pub(crate) fn refuse_window<R: Runtime>(url: &Url) -> NewWindowResponse<R> {
    log(&Refused::new(
        RefusedAction::NewWindow,
        url.scheme(),
        url.host_str(),
        url.port(),
    ));
    NewWindowResponse::Deny
}

pub(crate) fn log(refused: &Refused) {
    eprintln!("glint-desktop: {refused}");
}

/// The features wry turns off when it is given no arguments of its own.
const WEBVIEW2_FEATURES: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// Start the browser of `builder` with `arguments`, in `folder`: one folder is
/// for one set of arguments. For `e2e/window.mjs`, a debug build listens on the
/// WebView2 debugging port named in `GLINT_DESKTOP_DEBUG_PORT`, plus `offset`,
/// and uses a temporary folder. Release builds do not have this.
pub(crate) fn with_browser<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
    offset: u16,
    arguments: &str,
    folder: Option<PathBuf>,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(debug_assertions)]
    let port = std::env::var("GLINT_DESKTOP_DEBUG_PORT")
        .ok()
        .and_then(|port| port.parse::<u16>().ok())
        .map(|port| port + offset);
    #[cfg(not(debug_assertions))]
    let (port, _) = (None::<u16>, offset);
    let (arguments, folder) = match port {
        Some(port) => (
            format!("{arguments} --remote-debugging-port={port} --remote-allow-origins=*"),
            Some(std::env::temp_dir().join(format!("glint-desktop-debug-{port}"))),
        ),
        None => (arguments.to_owned(), folder),
    };
    if arguments.is_empty() {
        return builder;
    }
    let builder = builder.additional_browser_args(&format!("{WEBVIEW2_FEATURES} {arguments}"));
    match folder {
        Some(folder) => builder.data_directory(folder),
        None => builder,
    }
}

/// Open the one manager window.
///
/// # Errors
///
/// Tauri's, when the window cannot be created.
pub fn open_window<R: Runtime, M: Manager<R>>(app: &M) -> tauri::Result<WebviewWindow<R>> {
    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()));
    let window = with_browser(builder, 0, "", None)
        .title("Glint")
        .inner_size(1100.0, 720.0)
        .min_inner_size(720.0, 480.0)
        .on_navigation(may_navigate)
        .on_new_window(|url, _| refuse_window(&url))
        .build()?;
    let handle = window.app_handle().clone();
    window.on_window_event(move |event| match event {
        WindowEvent::DragDrop(event) => handle.state::<Files>().on_drag(event),
        WindowEvent::Moved(_)
        | WindowEvent::Resized(_)
        | WindowEvent::ScaleFactorChanged { .. } => preview_window::follow(&handle),
        // The app ends with its last window.
        WindowEvent::CloseRequested { .. } => preview_window::close(&handle),
        _ => {}
    });
    Ok(window)
}

/// Open the manager window and run until it closes. `file` is a package to
/// review first, from "Open with".
pub fn run(file: Option<PathBuf>) -> ExitCode {
    #[cfg(glint_desktop_no_ui)]
    {
        drop(file);
        eprintln!(
            "glint-desktop: built without the web UI (apps/desktop/dist was missing at compile \
             time); run `corepack pnpm@10.18.0 --filter @glint/desktop build` and rebuild"
        );
        ExitCode::FAILURE
    }
    #[cfg(not(glint_desktop_no_ui))]
    {
        let result = configure(tauri::Builder::default(), Bridge::from_env(), file)
            .setup(|app| {
                open_window(app)?;
                Ok(())
            })
            .build(context());
        match result {
            Ok(app) => {
                app.run(|app, event| {
                    if matches!(event, RunEvent::Exit) {
                        app.state::<Files>().clear();
                    }
                });
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("glint-desktop: {error}");
                ExitCode::FAILURE
            }
        }
    }
}
