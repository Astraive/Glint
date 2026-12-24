//! What a new plan changes for the user (PRF-007): the surfaces of two plans
//! of one profile, side by side, so that an update can be shown before it is
//! made.

use std::collections::BTreeSet;

use crate::plan::{ResolvedPlan, ResolvedSurface, SurfaceStatus};

/// What happens to one surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SurfaceEffect {
    /// The same release supplies it.
    Unchanged,
    /// Another version of the same theme supplies it.
    Updated,
    /// Another theme supplies it: the one that did no longer has it. This is
    /// the fallback to the base theme or the default theme.
    Replaced,
    /// It was not there before.
    Added,
    /// Nothing supplies it any more.
    Removed,
}

impl SurfaceEffect {
    /// The stable name.
    pub const fn as_str(self) -> &'static str {
        match self {
            SurfaceEffect::Unchanged => "unchanged",
            SurfaceEffect::Updated => "updated",
            SurfaceEffect::Replaced => "replaced",
            SurfaceEffect::Added => "added",
            SurfaceEffect::Removed => "removed",
        }
    }
}

/// One surface before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceChange {
    /// Surface id, e.g. `dock`.
    pub surface: String,
    /// The release that supplies it now, `id@version`.
    pub before: Option<String>,
    /// The release that would supply it.
    pub after: Option<String>,
    /// What happens to it.
    pub effect: SurfaceEffect,
    /// Its place or size changes, on some monitor at least.
    pub moved: bool,
    /// The capability this host lacks, when it would not be shown.
    pub blocked: Option<String>,
}

/// Every surface of either plan, ordered by surface id.
pub fn compare(before: &ResolvedPlan, after: &ResolvedPlan) -> Vec<SurfaceChange> {
    let label =
        |surface: &ResolvedSurface| format!("{}@{}", surface.theme.key.id(), surface.theme.version);
    let ids: BTreeSet<&String> = before
        .surfaces
        .keys()
        .chain(after.surfaces.keys())
        .collect();
    ids.into_iter()
        .map(|id| {
            let old = before.surfaces.get(id);
            let new = after.surfaces.get(id);
            let effect = match (old, new) {
                (Some(old), Some(new)) if old.theme == new.theme => SurfaceEffect::Unchanged,
                (Some(old), Some(new)) if old.theme.key == new.theme.key => SurfaceEffect::Updated,
                (Some(_), Some(_)) => SurfaceEffect::Replaced,
                (None, _) => SurfaceEffect::Added,
                (_, None) => SurfaceEffect::Removed,
            };
            SurfaceChange {
                surface: id.clone(),
                before: old.map(label),
                after: new.map(label),
                effect,
                moved: matches!((old, new), (Some(old), Some(new))
                    if old.definition.placement != new.definition.placement
                        || old.monitors != new.monitors
                        || old.workspaces != new.workspaces),
                blocked: new.and_then(|surface| match &surface.status {
                    SurfaceStatus::Blocked { capability } => Some(capability.clone()),
                    _ => None,
                }),
            }
        })
        .collect()
}
