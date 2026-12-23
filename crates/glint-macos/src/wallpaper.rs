//! The wallpaper per display through `NSWorkspace` (MAC-003). AppKit wants the
//! main thread, so this only works there.
#![allow(unsafe_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use glint_installer::{NativeError, NativeErrorKind};
use glint_system::wallpaper::WallpaperBackend;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{
    NSScreen, NSWorkspace, NSWorkspaceDesktopImageAllowClippingKey,
    NSWorkspaceDesktopImageScalingKey,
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
}

fn failure(why: impl Into<String>) -> NativeError {
    NativeError::new(NativeErrorKind::Failure, why)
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
    // SAFETY: the options come from macOS itself or are the two numbers that
    // `restore` makes for keys that take a number.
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

fn keys() -> (&'static NSString, &'static NSString) {
    // SAFETY: constant strings of the framework.
    unsafe {
        (
            NSWorkspaceDesktopImageScalingKey,
            NSWorkspaceDesktopImageAllowClippingKey,
        )
    }
}

impl WallpaperBackend for MacosWallpaper {
    fn displays(&self) -> Result<Vec<String>, NativeError> {
        Ok(screens()?.into_iter().map(|(name, _)| name).collect())
    }

    fn get(&self, display: &str) -> Result<String, NativeError> {
        let screen = screen(display)?;
        let path = path_on(&screen).ok_or_else(|| {
            NativeError::new(
                NativeErrorKind::Unavailable,
                "macOS does not say what it shows, so it could not come back",
            )
        })?;
        let options = NSWorkspace::sharedWorkspace().desktopImageOptionsForScreen(&screen);
        let (scaling, clipping) = keys();
        let option = |key| number(options.as_deref()?, key);
        let shown = Shown {
            path,
            scaling: option(scaling).map(|number| number.as_isize()),
            clipping: option(clipping).map(|number| number.as_bool()),
        };
        serde_json::to_string(&shown).map_err(|error| failure(error.to_string()))
    }

    fn set(&mut self, display: &str, picture: &Path) -> Result<(), NativeError> {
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
            .unwrap_or_else(|| NSDictionary::new());
        show(&screen, path, &options)
    }

    fn restore(&mut self, display: &str, state: &str) -> Result<(), NativeError> {
        let shown: Shown =
            serde_json::from_str(state).map_err(|error| failure(error.to_string()))?;
        let screen = screen(display)?;
        let (scaling, clipping) = keys();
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
        let values: Vec<&AnyObject> = values.iter().map(|value| &**value).collect();
        show(
            &screen,
            &shown.path,
            &NSDictionary::from_slices(&names, &values),
        )
    }
}

fn any(number: &NSNumber) -> Retained<AnyObject> {
    let object: &AnyObject = number;
    object.retain()
}
