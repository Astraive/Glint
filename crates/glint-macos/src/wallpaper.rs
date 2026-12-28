//! The wallpaper per display through `NSWorkspace` (MAC-003). AppKit wants the
//! main thread, so this works there, and from any other while the main one serves
//! the [surface host](crate::with_application).
#![allow(unsafe_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use glint_installer::{NativeError, NativeErrorKind};
use glint_system::wallpaper::WallpaperBackend;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{
    NSColor, NSColorSpace, NSScreen, NSWorkspace, NSWorkspaceDesktopImageAllowClippingKey,
    NSWorkspaceDesktopImageFillColorKey, NSWorkspaceDesktopImageScalingKey,
};
use objc2_foundation::{NSDate, NSDictionary, NSNumber, NSRunLoop, NSString, NSURL};
use serde::{Deserialize, Serialize};

/// How long macOS may take to show a picture.
const PATIENCE: Duration = Duration::from_secs(5);

/// The displays of this Mac, named by their display number.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacosWallpaper;

/// What a display shows, as far as macOS tells: for a dynamic wallpaper or one
/// per Space that is the file of the moment.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    path: String,
    /// `NSImageScaling`, when macOS gives one.
    scaling: Option<isize>,
    clipping: Option<bool>,
    /// What shows beside the picture, as red, green, blue and alpha in sRGB.
    fill: Option<[u8; 4]>,
}

fn failure(why: impl Into<String>) -> NativeError {
    NativeError::new(NativeErrorKind::Failure, why)
}

/// Runs `job` on the main thread. The core has another one while AppKit shows
/// surfaces.
fn on_main<T: Send>(job: impl FnOnce() -> T + Send) -> T {
    if crate::host::is_running() {
        dispatch2::run_on_main(|_| job())
    } else {
        job()
    }
}

fn screens() -> Result<Vec<(String, Retained<NSScreen>)>, NativeError> {
    let main = MainThreadMarker::new()
        .ok_or_else(|| failure("macOS shows wallpapers from the main thread only"))?;
    let key = NSString::from_str("NSScreenNumber");
    Ok(NSScreen::screens(main)
        .to_vec()
        .into_iter()
        .filter_map(|screen| {
            let number = screen.deviceDescription().objectForKey(&key)?;
            let number = number.downcast::<NSNumber>().ok()?;
            Some((number.as_isize().to_string(), screen))
        })
        .collect())
}

fn screen(display: &str) -> Result<Retained<NSScreen>, NativeError> {
    screens()?
        .into_iter()
        .find_map(|(name, screen)| (name == display).then_some(screen))
        .ok_or_else(|| NativeError::new(NativeErrorKind::Unavailable, "it is not attached"))
}

fn path_on(screen: &NSScreen) -> Option<String> {
    let url = NSWorkspace::sharedWorkspace().desktopImageURLForScreen(screen)?;
    Some(url.path()?.to_string())
}

type Options = NSDictionary<NSString, AnyObject>;

fn show(screen: &NSScreen, path: &str, options: &Options) -> Result<(), NativeError> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    // SAFETY: the options come from macOS itself or are the values that
    // `restore` makes, each of the type that its key takes.
    unsafe {
        NSWorkspace::sharedWorkspace()
            .setDesktopImageURL_forScreen_options_error(&url, screen, options)
    }
    .map_err(|error| failure(format!("macOS refused the picture: {error}")))?;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let now = path_on(screen);
        if now.as_deref() == Some(path) {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(failure(format!("macOS shows {now:?} instead of {path}")));
        }
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
    }
}

/// The number that `options` hold for `key`.
fn number(options: &Options, key: &NSString) -> Option<Retained<NSNumber>> {
    options.objectForKey(key)?.downcast::<NSNumber>().ok()
}

/// The colour that `options` hold for `key`. One without components, like a
/// pattern, is left out.
fn colour(options: &Options, key: &NSString) -> Option<[u8; 4]> {
    let colour = options.objectForKey(key)?.downcast::<NSColor>().ok()?;
    let colour = colour.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let parts = [
        colour.redComponent(),
        colour.greenComponent(),
        colour.blueComponent(),
        colour.alphaComponent(),
    ];
    // In range, so nothing is cut off.
    Some(parts.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8))
}

/// Scaling, clipping and fill colour.
fn keys() -> [&'static NSString; 3] {
    // SAFETY: constant strings of the framework.
    unsafe {
        [
            NSWorkspaceDesktopImageScalingKey,
            NSWorkspaceDesktopImageAllowClippingKey,
            NSWorkspaceDesktopImageFillColorKey,
        ]
    }
}

impl WallpaperBackend for MacosWallpaper {
    fn displays(&self) -> Result<Vec<String>, NativeError> {
        on_main(|| Ok(screens()?.into_iter().map(|(name, _)| name).collect()))
    }

    fn get(&self, display: &str) -> Result<String, NativeError> {
        on_main(|| {
            let screen = screen(display)?;
            let path = path_on(&screen).ok_or_else(|| {
                NativeError::new(
                    NativeErrorKind::Unavailable,
                    "macOS does not say what it shows, so it could not come back",
                )
            })?;
            if matches!(Path::new(&path).try_exists(), Ok(false)) {
                return Err(NativeError::new(
                    NativeErrorKind::Unavailable,
                    "the file of the wallpaper is gone, so it could not come back",
                ));
            }
            let options = NSWorkspace::sharedWorkspace().desktopImageOptionsForScreen(&screen);
            let [scaling, clipping, fill] = keys();
            let option = |key| number(options.as_deref()?, key);
            let shown = Shown {
                path,
                scaling: option(scaling).map(|number| number.as_isize()),
                // macOS leaves the key out for its default, which is `false`.
                clipping: Some(option(clipping).is_some_and(|number| number.as_bool())),
                fill: options.as_deref().and_then(|options| colour(options, fill)),
            };
            serde_json::to_string(&shown).map_err(|error| failure(error.to_string()))
        })
    }

    fn set(&mut self, display: &str, picture: &Path) -> Result<(), NativeError> {
        on_main(|| {
            let screen = screen(display)?;
            // The path macOS gives back has no links in it.
            let picture = picture
                .canonicalize()
                .map_err(|error| failure(error.to_string()))?;
            let path = picture
                .to_str()
                .ok_or_else(|| failure("the picture's path is not Unicode"))?;
            let options = NSWorkspace::sharedWorkspace()
                .desktopImageOptionsForScreen(&screen)
                .unwrap_or_default();
            show(&screen, path, &options)
        })
    }

    fn restore(&mut self, display: &str, state: &str) -> Result<(), NativeError> {
        on_main(|| {
            let shown: Shown =
                serde_json::from_str(state).map_err(|error| failure(error.to_string()))?;
            let screen = screen(display)?;
            let [scaling, clipping, fill] = keys();
            let mut names = Vec::new();
            let mut values: Vec<Retained<AnyObject>> = Vec::new();
            if let Some(value) = shown.scaling {
                names.push(scaling);
                values.push(any(&NSNumber::new_isize(value)));
            }
            if let Some(value) = shown.clipping {
                names.push(clipping);
                values.push(any(&NSNumber::new_bool(value)));
            }
            if let Some(parts) = shown.fill {
                let [red, green, blue, alpha] = parts.map(|part| f64::from(part) / 255.0);
                names.push(fill);
                values.push(any(&NSColor::colorWithSRGBRed_green_blue_alpha(
                    red, green, blue, alpha,
                )));
            }
            let values: Vec<&AnyObject> = values.iter().map(|value| &**value).collect();
            show(
                &screen,
                &shown.path,
                &NSDictionary::from_slices(&names, &values),
            )
        })
    }
}

fn any(object: &AnyObject) -> Retained<AnyObject> {
    object.retain()
}
