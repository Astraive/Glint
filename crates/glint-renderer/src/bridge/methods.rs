//! The requests a page can make. The list is closed: a name or a parameter that
//! is not here is refused before anything is looked up.

use std::collections::BTreeSet;

use glint_events::{Snapshot, SystemEvent, Topic};
use glint_platform::{CapabilityId, registry};
use glint_surfaces::parse_surface_id;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{BRIDGE_VERSION, BridgeError, Seen};

/// The longest text setting, in UTF-16 units as the SDK counts them.
const MAX_TEXT: usize = 1024;
const MAX_REQUEST_ID: usize = 64;

/// A request before its method is known.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Envelope {
    version: u32,
    pub(super) request_id: String,
    method: String,
    params: Value,
}

impl Envelope {
    /// `None` for a text that nobody can answer.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let envelope: Self = serde_json::from_str(text).ok()?;
        (!envelope.request_id.is_empty() && envelope.request_id.len() <= MAX_REQUEST_ID)
            .then_some(envelope)
    }

    pub(super) fn method(&self) -> &str {
        &self.method
    }
}

/// A small, inert value of a theme.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub(super) enum Setting {
    Flag(bool),
    Number(f64),
    Text(String),
}

impl Setting {
    pub(super) fn json(&self) -> Value {
        match self {
            Self::Flag(value) => json!(value),
            // JavaScript has one number type; a whole number stays one.
            Self::Number(value) if value.fract() == 0.0 && value.abs() < 9e15 => {
                json!(*value as i64)
            }
            Self::Number(value) => json!(value),
            Self::Text(value) => json!(value),
        }
    }

    fn check(self) -> Result<Self, BridgeError> {
        match &self {
            Self::Text(text) if text.encode_utf16().count() > MAX_TEXT => {
                Err(BridgeError::unsupported("the text is too long"))
            }
            _ => Ok(self),
        }
    }
}

/// A request that is well formed. It is not allowed yet.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Method {
    GetCapability(CapabilityId),
    SubscribeCapabilities(Vec<CapabilityId>),
    Snapshot(Vec<Topic>),
    SubscribeEvents(Vec<Topic>),
    ToggleSurface(String),
    ShowSurface(String),
    CloseSurface(String),
    SetAudio(AudioParams),
    SetBrightness(u8),
    SwitchWorkspace(u32),
    Sleep,
    ShutDown { restart: bool },
    GetSetting(String),
    SetSetting(String, Setting),
    GetContext,
    GetTokens,
    Publish(String, Setting),
    SubscribeChannel(String),
    CloseSubscription,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdsParams {
    ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TopicsParams {
    topics: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AudioParams {
    pub(super) percent: Option<u8>,
    pub(super) muted: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrightnessParams {
    percent: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexParams {
    index: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShutDownParams {
    restart: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyParams {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingParams {
    key: String,
    value: Setting,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelParams {
    channel: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishParams {
    channel: String,
    value: Setting,
}

fn params<T: DeserializeOwned>(value: &Value) -> Result<T, BridgeError> {
    T::deserialize(value).map_err(|_| BridgeError::unsupported("the parameters are not valid"))
}

fn capability(id: &str) -> Result<CapabilityId, BridgeError> {
    CapabilityId::parse(id)
        .ok()
        .filter(|id| registry::is_registered(id.as_str()))
        .ok_or_else(|| BridgeError::unsupported("no such capability"))
}

fn surface(value: &Value) -> Result<String, BridgeError> {
    let IdParams { id } = params(value)?;
    match parse_surface_id(&id) {
        Ok(_) => Ok(id),
        Err(_) => Err(BridgeError::unsupported("not a surface ID")),
    }
}

/// Keys and channels: 1 to 64 letters, digits, `_` and `-`, a letter first.
fn name(name: String) -> Result<String, BridgeError> {
    let valid = name.len() <= 64
        && name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    if valid {
        Ok(name)
    } else {
        Err(BridgeError::unsupported("not a valid name"))
    }
}

fn distinct<T: Ord>(items: Vec<T>) -> Result<Vec<T>, BridgeError> {
    if items.is_empty() || items.iter().collect::<BTreeSet<_>>().len() != items.len() {
        return Err(BridgeError::unsupported("name at least one, each once"));
    }
    Ok(items)
}

fn topics(value: &Value) -> Result<Vec<Topic>, BridgeError> {
    let TopicsParams { topics } = params(value)?;
    let topics: Result<Vec<Topic>, BridgeError> = topics
        .iter()
        .map(|name| match name.as_str() {
            "audio" => Ok(Topic::Audio),
            "battery" => Ok(Topic::Battery),
            "brightness" => Ok(Topic::Brightness),
            "clock" => Ok(Topic::Clock),
            "network" => Ok(Topic::Network),
            "workspaces" => Ok(Topic::Workspaces),
            _ => Err(BridgeError::unsupported("no such topic")),
        })
        .collect();
    distinct(topics?)
}

/// The capability a topic needs. The SDK has the same table.
pub(super) fn topic_capability(topic: Topic) -> Option<&'static str> {
    match topic {
        Topic::Audio => Some("system.audio.read"),
        Topic::Battery => Some("system.battery.read"),
        Topic::Brightness => Some("system.brightness.read"),
        Topic::Clock => None,
        Topic::Network => Some("system.network.read"),
        Topic::Workspaces => Some("desktop.workspaces.read"),
    }
}

impl Method {
    pub(super) fn parse(envelope: &Envelope) -> Result<Self, BridgeError> {
        if envelope.version != BRIDGE_VERSION {
            return Err(BridgeError::unsupported(format!(
                "this host speaks bridge version {BRIDGE_VERSION}"
            )));
        }
        let value = &envelope.params;
        Ok(match envelope.method.as_str() {
            "capabilities.get" => Self::GetCapability(capability(&params::<IdParams>(value)?.id)?),
            "capabilities.subscribe" => {
                let ids: Result<Vec<_>, _> = params::<IdsParams>(value)?
                    .ids
                    .iter()
                    .map(|id| capability(id))
                    .collect();
                Self::SubscribeCapabilities(distinct(ids?)?)
            }
            "events.snapshot" => Self::Snapshot(topics(value)?),
            "events.subscribe" => Self::SubscribeEvents(topics(value)?),
            "surfaces.toggle" => Self::ToggleSurface(surface(value)?),
            "surfaces.show" => Self::ShowSurface(surface(value)?),
            "surfaces.close" => Self::CloseSurface(surface(value)?),
            "system.audio.set" => {
                let change: AudioParams = params(value)?;
                if change.percent.is_none_or(|percent| percent > 100)
                    && (change.percent.is_some() || change.muted.is_none())
                {
                    return Err(BridgeError::unsupported(
                        "give a volume of 0 to 100 or a mute state",
                    ));
                }
                Self::SetAudio(change)
            }
            "system.brightness.set" => match params(value)? {
                BrightnessParams { percent } if percent <= 100 => Self::SetBrightness(percent),
                _ => return Err(BridgeError::unsupported("give a brightness of 0 to 100")),
            },
            "desktop.workspaces.switch" => match params(value)? {
                IndexParams { index: 0 } => {
                    return Err(BridgeError::unsupported("workspaces are counted from 1"));
                }
                IndexParams { index } => Self::SwitchWorkspace(index),
            },
            "system.power.sleep" => {
                params::<NoParams>(value)?;
                Self::Sleep
            }
            "system.power.shutdown" => Self::ShutDown {
                restart: params::<ShutDownParams>(value)?.restart,
            },
            "theme.storage.get" => Self::GetSetting(name(params::<KeyParams>(value)?.key)?),
            "theme.storage.set" => {
                let SettingParams { key, value } = params(value)?;
                Self::SetSetting(name(key)?, value.check()?)
            }
            "theme.context.get" => {
                params::<NoParams>(value)?;
                Self::GetContext
            }
            "theme.tokens.get" => {
                params::<NoParams>(value)?;
                Self::GetTokens
            }
            "theme.channel.publish" => {
                let PublishParams { channel, value } = params(value)?;
                Self::Publish(name(channel)?, value.check()?)
            }
            "theme.channel.subscribe" => {
                Self::SubscribeChannel(name(params::<ChannelParams>(value)?.channel)?)
            }
            "subscription.close" => {
                params::<NoParams>(value)?;
                Self::CloseSubscription
            }
            _ => return Err(BridgeError::unsupported("this host has no such method")),
        })
    }

    /// The capabilities it needs, and whether it changes something with them.
    pub(super) fn capabilities(&self) -> Vec<(&'static str, bool)> {
        match self {
            Self::Snapshot(topics) | Self::SubscribeEvents(topics) => topics
                .iter()
                .filter_map(|topic| topic_capability(*topic))
                .map(|id| (id, false))
                .collect(),
            Self::SetAudio(_) => vec![("system.audio.write", true)],
            Self::SetBrightness(_) => vec![("system.brightness.write", true)],
            Self::SwitchWorkspace(_) => vec![("desktop.workspaces.switch", true)],
            Self::Sleep => vec![("system.power.sleep", true)],
            Self::ShutDown { .. } => vec![("system.power.shutdown", true)],
            // About the theme itself, or, for a capability, only what it may do.
            Self::GetCapability(_)
            | Self::SubscribeCapabilities(_)
            | Self::ToggleSurface(_)
            | Self::ShowSurface(_)
            | Self::CloseSurface(_)
            | Self::GetSetting(_)
            | Self::SetSetting(..)
            | Self::GetContext
            | Self::GetTokens
            | Self::Publish(..)
            | Self::SubscribeChannel(_)
            | Self::CloseSubscription => Vec::new(),
        }
    }
}

/// A reading as `@glint/types` has it.
pub(super) fn reading(event: SystemEvent) -> Value {
    match event {
        SystemEvent::Volume(volume) => json!({
            "topic": "audio", "percent": volume.percent(), "muted": volume.muted(),
        }),
        SystemEvent::Battery(battery) => json!({
            "topic": "battery", "percent": battery.percent(), "charging": battery.charging(),
        }),
        SystemEvent::Brightness(brightness) => json!({
            "topic": "brightness", "percent": brightness.percent(),
        }),
        SystemEvent::Clock { unix_seconds } => json!({
            "topic": "clock", "unixSeconds": unix_seconds,
        }),
        SystemEvent::Network { online } => json!({ "topic": "network", "online": online }),
        SystemEvent::Workspaces(workspaces) => json!({
            "topic": "workspaces", "active": workspaces.active(), "count": workspaces.count(),
        }),
    }
}

pub(super) fn snapshot(snapshot: &Snapshot) -> Value {
    let values: Vec<Value> = snapshot
        .values
        .iter()
        .map(|event| reading(*event))
        .collect();
    json!({ "sequence": snapshot.sequence, "values": values })
}

pub(super) fn capabilities(ids: &[CapabilityId], seen: &[Seen]) -> Value {
    ids.iter()
        .zip(seen)
        .map(|(id, seen)| json!({ "id": id.as_str(), "availability": seen.json() }))
        .collect()
}
