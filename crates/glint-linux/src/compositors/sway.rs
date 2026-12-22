//! Sway IPC version, workspace snapshots, and workspace change notifications.

use glint_platform::CapabilityError;
use serde::{Deserialize, de::DeserializeOwned};

use super::{ProtocolObservation, check_session, failure, unsupported};
use crate::{Compositor, SessionDiscovery};

const MAGIC: &[u8] = b"i3-ipc";
const GET_WORKSPACES: u32 = 1;
const GET_VERSION: u32 = 7;
const EVENT_MASK: u32 = 1 << 31;
const WORKSPACE_EVENT: u32 = EVENT_MASK;

/// Read-only decoder for records from a session with Sway version evidence.
#[derive(Debug)]
pub struct Provider {
    version: (u32, u32, u32),
}

impl Provider {
    /// Recognize a complete Sway GET_VERSION reply in the supplied context.
    ///
    /// The shared i3/Sway frame header does not identify Sway. A reply must
    /// also report the exact Sway variant. This does not authenticate a peer.
    pub fn detect(
        session: &SessionDiscovery,
        observation: ProtocolObservation<'_>,
    ) -> Result<Self, CapabilityError> {
        check_session(session, Compositor::Sway)?;
        let bytes = observation.message()?;
        if bytes.len() >= MAGIC.len() && !bytes.starts_with(MAGIC) {
            return Err(unsupported(
                "No i3-compatible IPC header in the Sway version observation.",
            ));
        }
        let version: VersionReply = parse(frame(bytes)?.payload(GET_VERSION)?)?;
        if version.variant.as_deref() != Some("sway") {
            return Err(unsupported(
                "The IPC version reply did not identify the Sway variant.",
            ));
        }
        Ok(Self {
            version: (version.major, version.minor, version.patch),
        })
    }

    /// The reported major, minor, and patch version.
    pub fn version(&self) -> (u32, u32, u32) {
        self.version
    }

    /// Decode a complete GET_WORKSPACES reply without changing its order.
    pub fn workspace_snapshot(
        &self,
        observation: ProtocolObservation<'_>,
    ) -> Result<Vec<Workspace>, CapabilityError> {
        parse(frame(observation.message()?)?.payload(GET_WORKSPACES)?)
    }

    /// Decode a workspace event from the same session; other event types are
    /// ignored. These notifications do not replace a workspace snapshot:
    /// the embedded tree nodes use different focus semantics.
    pub fn workspace_event(
        &self,
        observation: ProtocolObservation<'_>,
    ) -> Result<Option<WorkspaceEvent>, CapabilityError> {
        let frame = frame(observation.message()?)?;
        if frame.kind != WORKSPACE_EVENT && frame.kind & EVENT_MASK != 0 {
            return Ok(None);
        }

        let event: EventReply = parse(frame.payload(WORKSPACE_EVENT)?)?;
        let change = match event.change.as_str() {
            "init" => WorkspaceChange::Init,
            "empty" => WorkspaceChange::Empty,
            "focus" => WorkspaceChange::Focus,
            "move" => WorkspaceChange::Move,
            "rename" => WorkspaceChange::Rename,
            "urgent" => WorkspaceChange::Urgent,
            "reload" => WorkspaceChange::Reload,
            value if value.trim().is_empty() => {
                return Err(failure("The Sway workspace change is missing its name."));
            }
            _ => WorkspaceChange::Other(event.change),
        };
        if match change {
            WorkspaceChange::Reload => event.old.is_some() || event.current.is_some(),
            WorkspaceChange::Other(_) => false,
            _ => event.current.is_none(),
        } {
            return Err(failure(
                "The Sway workspace event has an unexpected workspace reference.",
            ));
        }
        Ok(Some(WorkspaceEvent {
            change,
            old: event.old,
            current: event.current,
        }))
    }
}

/// Workspace fields as reported in a Sway GET_WORKSPACES reply.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Workspace {
    /// Compositor node ID, valid in the observed session.
    pub id: u64,
    /// Reported workspace number, or -1 for an unnumbered name.
    #[serde(rename = "num")]
    pub number: i32,
    /// Compositor-supplied workspace name.
    pub name: String,
    /// Associated output, if reported.
    pub output: Option<String>,
    /// Whether the workspace is visible on its output.
    pub visible: bool,
    /// Whether the default seat focuses this workspace.
    pub focused: bool,
    /// Whether a window in the workspace requests attention.
    pub urgent: bool,
}

/// Workspace node reference from an event, not a full workspace snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WorkspaceRef {
    /// Compositor node ID, valid in the observed session.
    pub id: u64,
    /// Compositor-supplied workspace name at the time of the event.
    pub name: String,
    /// Associated output, if reported.
    pub output: Option<String>,
}

/// The reported Sway workspace change.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WorkspaceChange {
    /// Workspace created.
    Init,
    /// Empty workspace being destroyed.
    Empty,
    /// Focus changed.
    Focus,
    /// Workspace moved to an output.
    Move,
    /// Workspace renamed.
    Rename,
    /// Workspace urgency changed.
    Urgent,
    /// Sway reloaded its configuration.
    Reload,
    /// A new or unrecognized change name, without inferred meaning.
    Other(String),
}

/// Change notification with the compositor's nullable workspace references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEvent {
    /// What changed.
    pub change: WorkspaceChange,
    /// Prior workspace when reported, such as during a focus change.
    pub old: Option<WorkspaceRef>,
    /// Workspace affected by the event, if any.
    pub current: Option<WorkspaceRef>,
}

#[derive(Deserialize)]
struct VersionReply {
    variant: Option<String>,
    major: u32,
    minor: u32,
    patch: u32,
}

#[derive(Deserialize)]
struct EventReply {
    change: String,
    old: Option<WorkspaceRef>,
    current: Option<WorkspaceRef>,
}

struct Frame<'a> {
    kind: u32,
    bytes: &'a [u8],
}

impl<'a> Frame<'a> {
    fn payload(self, expected: u32) -> Result<&'a [u8], CapabilityError> {
        if self.kind != expected {
            return Err(failure("The Sway IPC record is not the expected type."));
        }
        Ok(self.bytes)
    }
}

fn frame(bytes: &[u8]) -> Result<Frame<'_>, CapabilityError> {
    let Some((header, payload)) = bytes.split_first_chunk::<14>() else {
        return Err(failure("The Sway IPC frame header is incomplete."));
    };
    let [magic @ .., a, b, c, d, e, f, g, h] = *header;
    if magic != MAGIC[..]
        || usize::try_from(u32::from_ne_bytes([a, b, c, d])).ok() != Some(payload.len())
    {
        return Err(failure("The Sway IPC frame does not match its header."));
    }
    Ok(Frame {
        kind: u32::from_ne_bytes([e, f, g, h]),
        bytes: payload,
    })
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, CapabilityError> {
    serde_json::from_slice(bytes).map_err(|_| failure("The Sway IPC record has unexpected JSON."))
}
