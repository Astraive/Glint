//! Niri IPC version, workspace snapshots, and workspace stream events.

use std::collections::HashSet;

use glint_platform::CapabilityError;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::{ProtocolObservation, check_session, failure};
use crate::{Compositor, SessionDiscovery};

/// Read-only decoder for records from a session with Niri version evidence.
#[derive(Debug)]
pub struct Provider {
    version: String,
}

impl Provider {
    /// Recognize a complete Niri `Version` reply in the supplied context.
    ///
    /// The reply envelope is protocol evidence. The version text is supplied
    /// by the build and need not contain the name "niri".
    pub fn detect(
        session: &SessionDiscovery,
        observation: ProtocolObservation<'_>,
    ) -> Result<Self, CapabilityError> {
        check_session(session, Compositor::Niri)?;
        let VersionReply::Version(version) = response(observation)?;
        if version.trim().is_empty() {
            return Err(failure("The Niri version reply has no version string."));
        }
        Ok(Self { version })
    }

    /// Version string reported by the compositor.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Decode a complete `Workspaces` reply without sorting by output or index.
    pub fn workspace_snapshot(
        &self,
        observation: ProtocolObservation<'_>,
    ) -> Result<Vec<Workspace>, CapabilityError> {
        let WorkspacesReply::Workspaces(workspaces) = response(observation)?;
        check_ids(&workspaces)?;
        Ok(workspaces)
    }

    /// Decode one newline-terminated event; unrelated events are ignored.
    pub fn workspace_event(
        &self,
        observation: ProtocolObservation<'_>,
    ) -> Result<Option<WorkspaceEvent>, CapabilityError> {
        let raw: Value = parse_line(observation)?;
        let object = raw
            .as_object()
            .filter(|object| object.len() == 1)
            .ok_or_else(|| failure("The Niri event does not have one event name."))?;
        let Some(name) = object.keys().next().map(String::as_str) else {
            return Err(failure("The Niri event does not have a name."));
        };
        match name {
            "WorkspacesChanged" | "WorkspaceActivated" | "WorkspaceUrgencyChanged" => {}
            // A reply can appear on this connection before the stream starts.
            "Ok" | "Err" => return Err(failure("A Niri reply is not an event.")),
            _ => return Ok(None),
        }

        let event = serde_json::from_value(raw)
            .map_err(|_| failure("The Niri workspace event has unexpected fields."))?;
        if let WorkspaceEvent::WorkspacesChanged { workspaces } = &event {
            check_ids(workspaces)?;
        }
        Ok(Some(event))
    }
}

/// Workspace fields as reported by Niri.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Workspace {
    /// Workspace identifier, stable when the workspace moves or is reordered.
    pub id: u64,
    /// Output-relative position, not a unique or stable identity.
    #[serde(rename = "idx")]
    pub index: u8,
    /// Workspace name, if named.
    pub name: Option<String>,
    /// Output name, or none when no output is assigned.
    pub output: Option<String>,
    /// Whether this workspace is active on its output.
    #[serde(rename = "is_active")]
    pub active: bool,
    /// Whether this is the focused workspace across outputs.
    #[serde(rename = "is_focused")]
    pub focused: bool,
    /// Whether the workspace has an urgent window.
    #[serde(rename = "is_urgent")]
    pub urgent: bool,
}

/// Workspace changes from Niri's event stream, not locally inferred updates.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub enum WorkspaceEvent {
    /// A replacement for the full workspace list, including removals.
    WorkspacesChanged {
        /// Complete workspace list in the reported order.
        workspaces: Vec<Workspace>,
    },
    /// A workspace became active on its output.
    WorkspaceActivated {
        /// ID, not the output-relative index.
        id: u64,
        /// Whether it also became the sole globally focused workspace.
        focused: bool,
    },
    /// A workspace's urgency changed.
    WorkspaceUrgencyChanged {
        /// ID of the workspace whose urgency changed.
        id: u64,
        /// Whether an urgent window remains on the workspace.
        urgent: bool,
    },
}

#[derive(Deserialize)]
enum VersionReply {
    Version(String),
}

#[derive(Deserialize)]
enum WorkspacesReply {
    Workspaces(Vec<Workspace>),
}

fn parse_line<T: DeserializeOwned>(
    observation: ProtocolObservation<'_>,
) -> Result<T, CapabilityError> {
    let bytes = observation.message()?;
    let line = bytes
        .strip_suffix(b"\n")
        .filter(|line| !line.contains(&b'\n'))
        .ok_or_else(|| failure("The Niri IPC record is not one complete line."))?;
    serde_json::from_slice(line).map_err(|_| failure("The Niri IPC record has unexpected JSON."))
}

fn response<T: DeserializeOwned>(
    observation: ProtocolObservation<'_>,
) -> Result<T, CapabilityError> {
    let reply: Result<T, String> = parse_line(observation)?;
    reply.map_err(|_| failure("Niri reported an IPC request error."))
}

fn check_ids(workspaces: &[Workspace]) -> Result<(), CapabilityError> {
    let mut seen = HashSet::with_capacity(workspaces.len());
    if workspaces
        .iter()
        .any(|workspace| !seen.insert(workspace.id))
    {
        return Err(failure("The Niri workspace list repeats an ID."));
    }
    Ok(())
}
