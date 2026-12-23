//! Media players with the MPRIS interface.

use glint_platform::{CapabilityError, CapabilityErrorCode};

use super::{bus_error, failure, watch};
use crate::dbus::{Connection, Value};

const PREFIX: &str = "org.mpris.MediaPlayer2";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// What a player does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// It plays.
    Playing,
    /// It is paused.
    Paused,
    /// It has stopped.
    Stopped,
}

/// The current track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    /// What the player does.
    pub playback: Playback,
    /// The title, when the player gives one.
    pub title: Option<String>,
    /// The artists.
    pub artists: Vec<String>,
}

/// What a player can be asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaControl {
    /// Play, or pause when it plays.
    PlayPause,
    /// The next track.
    Next,
    /// The track before.
    Previous,
}

/// The player that plays; otherwise the first one by name.
fn player(bus: &mut Connection) -> Result<(String, Value), CapabilityError> {
    let names = bus
        .bus("ListNames", &[])
        .map_err(|error| bus_error("the session bus", &error))?;
    let mut names: Vec<&str> = names
        .iter()
        .flat_map(Value::list)
        .filter_map(Value::text)
        .filter(|name| {
            name.strip_prefix(PREFIX)
                .is_some_and(|rest| rest.starts_with('.'))
        })
        .collect();
    names.sort_unstable();
    let mut first = None;
    let mut last = failure(
        CapabilityErrorCode::TemporaryUnavailable,
        "no media player is running",
    );
    for name in names {
        match bus.properties(name, PATH, PLAYER) {
            Ok(state) if playback(&state) == Some(Playback::Playing) => {
                return Ok((name.to_owned(), state));
            }
            Ok(state) => first = first.or(Some((name.to_owned(), state))),
            // One that hangs or has just quit must not hide the others.
            Err(error) => last = bus_error("the media player", &error),
        }
    }
    first.ok_or(last)
}

fn playback(state: &Value) -> Option<Playback> {
    match state.get("PlaybackStatus")?.text()? {
        "Playing" => Some(Playback::Playing),
        "Paused" => Some(Playback::Paused),
        "Stopped" => Some(Playback::Stopped),
        _ => None,
    }
}

pub(super) fn read(bus: &mut Connection) -> Result<Media, CapabilityError> {
    let (_, state) = player(bus)?;
    let metadata = state.get("Metadata");
    let field = |name: &str| metadata.and_then(|metadata| metadata.get(name));
    Ok(Media {
        playback: playback(&state).ok_or_else(|| {
            failure(
                CapabilityErrorCode::AdapterFailure,
                "the media player reports no state",
            )
        })?,
        title: field("xesam:title")
            .and_then(Value::text)
            .filter(|title| !title.is_empty())
            .map(str::to_owned),
        artists: field("xesam:artist")
            .map(Value::list)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::text)
            .map(str::to_owned)
            .collect(),
    })
}

pub(super) fn control(bus: &mut Connection, control: MediaControl) -> Result<(), CapabilityError> {
    let (name, _) = player(bus)?;
    let member = match control {
        MediaControl::PlayPause => "PlayPause",
        MediaControl::Next => "Next",
        MediaControl::Previous => "Previous",
    };
    bus.call(&name, PATH, PLAYER, member, &[])
        .map(drop)
        .map_err(|error| bus_error("the media player", &error))
}

/// Players come and go, so the watch is for all of them.
pub(super) fn rules() -> Vec<String> {
    vec![
        format!(
            "type='signal',path='{PATH}',interface='org.freedesktop.DBus.Properties',\
             member='PropertiesChanged'"
        ),
        watch::owner_rule(&format!("arg0namespace='{PREFIX}'")),
    ]
}
