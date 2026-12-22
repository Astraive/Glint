//! Per-surface resolution diagnostics (PRF-003): where each surface comes
//! from and what the host allows it, in one structured record per surface.

use std::collections::BTreeSet;
use std::fmt;

use glint_schema::{PackageRelease, Profile};
use glint_surfaces::{SurfaceCapabilities, parse_surface_id};
use serde_json::{Value, json};

use crate::diagnostic::ResolveCode;
use crate::plan::ResolvedPlan;

/// What only the caller knows about the host. The daemon answers from its
/// capability snapshot and grant store.
pub trait HostFacts {
    /// The host mechanism behind a surface capability: the adapter, and its
    /// scope when it names one (`windows.appbar`).
    fn host(&self, capability: &str) -> String;
    /// The capability's state: `supported`, `read-only`, `experimental` or
    /// the stable capability error code that makes it unusable.
    fn capability(&self, capability: &str) -> String;
    /// Whether the user granted `capability` to exactly this release in the
    /// resolved profile. Informational; a grant is checked again on use.
    fn is_granted(&self, release: &PackageRelease, capability: &str) -> bool;
}

/// A capability the release behind a surface may ask permission for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PermissionReport {
    /// The declared capability id, e.g. `system.audio.read`.
    pub id: String,
    /// Whether the user granted it.
    pub granted: bool,
}

/// Why a surface does not come from the layer the profile asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceFallback {
    /// The release that could not be used, `id@version`.
    pub from: String,
    /// Stable reason; see [`crate::Fallback::reason`].
    pub reason: String,
    /// The release used instead, `id@version`; `None` when no layer provides
    /// the surface, so it is not shown.
    pub to: Option<String>,
}

/// One surface, explained with the fields documented in
/// `docs/architecture/profile-format.md` ("Resolution diagnostics").
///
/// `Display` writes the documented text form, one `field: value` per line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceReport {
    /// Surface id, e.g. `dock`.
    pub surface: String,
    /// The base or default release that supplies the surface when no
    /// override does, `id@version`; `None` when neither declares it.
    pub source: Option<String>,
    /// The override the profile names for this surface, `id@version`. It
    /// supplies the surface unless `fallback` says otherwise.
    pub override_theme: Option<String>,
    /// The host mechanism; see [`HostFacts::host`].
    pub host: String,
    /// The state of the surface's required capability; see
    /// [`HostFacts::capability`]. The surface shows only when it is usable.
    pub capability: String,
    /// What the release that supplies the surface may ask permission for.
    pub permissions: Vec<PermissionReport>,
    /// Set when the surface fell back.
    pub fallback: Option<SurfaceFallback>,
}

impl SurfaceReport {
    /// The stable JSON form, with every documented field present.
    pub fn to_json(&self) -> Value {
        json!({
            "surface": self.surface,
            "source": self.source,
            "override": self.override_theme,
            "host": self.host,
            "capability": self.capability,
            "permissions": self
                .permissions
                .iter()
                .map(|p| json!({ "id": p.id, "granted": p.granted }))
                .collect::<Vec<_>>(),
            "fallback": self.fallback.as_ref().map(|f| json!({
                "from": f.from,
                "reason": f.reason,
                "to": f.to,
            })),
        })
    }
}

impl fmt::Display for SurfaceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let or_none = |value: &Option<String>| value.as_deref().unwrap_or("none").to_owned();
        let permissions: Vec<String> = self
            .permissions
            .iter()
            .map(|p| {
                if p.granted {
                    p.id.clone()
                } else {
                    format!("{} (not granted)", p.id)
                }
            })
            .collect();
        writeln!(f, "source: {}", or_none(&self.source))?;
        writeln!(f, "override: {}", or_none(&self.override_theme))?;
        writeln!(f, "host: {}", self.host)?;
        writeln!(f, "capability: {}", self.capability)?;
        writeln!(
            f,
            "permissions: {}",
            if permissions.is_empty() {
                "none".to_owned()
            } else {
                permissions.join(", ")
            }
        )?;
        match &self.fallback {
            None => write!(f, "fallback: none"),
            Some(fallback) => write!(
                f,
                "fallback: {} ({} is unusable: {})",
                fallback.to.as_deref().unwrap_or("not shown"),
                fallback.from,
                fallback.reason
            ),
        }
    }
}

fn label(release: &PackageRelease) -> String {
    format!("{}@{}", release.key.id(), release.version)
}

/// The capability a surface id cannot be shown without; `None` for an id
/// outside the catalog.
fn required_capability(surface: &str) -> Option<String> {
    let kind = parse_surface_id(surface).ok()?;
    SurfaceCapabilities::for_kind(&kind)
        .required
        .first()
        .map(|id| id.as_str().to_owned())
}

/// Explain every surface of `plan`, including the ones `profile` names that
/// no layer provides, ordered by surface id.
pub fn inspect(
    profile: &Profile,
    plan: &ResolvedPlan,
    facts: &(impl HostFacts + ?Sized),
) -> Vec<SurfaceReport> {
    let ids: BTreeSet<&String> = plan
        .surfaces
        .keys()
        .chain(profile.surfaces.keys())
        .collect();
    ids.into_iter()
        .map(|id| {
            let resolved = plan.surfaces.get(id);
            let override_theme = profile
                .surfaces
                .get(id)
                .map(|theme| format!("{}@{}", theme.key.id(), theme.version));
            let capability = required_capability(id);
            let (host, state) = match &capability {
                Some(capability) => (facts.host(capability), facts.capability(capability)),
                None => ("none".to_owned(), "unknown-capability".to_owned()),
            };
            let permissions = resolved.map_or_else(Vec::new, |surface| {
                surface
                    .permissions
                    .iter()
                    .map(|capability| PermissionReport {
                        id: capability.clone(),
                        granted: facts.is_granted(&surface.theme, capability),
                    })
                    .collect()
            });
            let fallback = match resolved {
                Some(surface) => surface.fallback.as_ref().map(|fallback| SurfaceFallback {
                    from: fallback.theme.clone(),
                    reason: fallback.reason.clone(),
                    to: Some(label(&surface.theme)),
                }),
                None => override_theme.clone().map(|from| SurfaceFallback {
                    from,
                    reason: unresolved_reason(plan, id).to_owned(),
                    to: None,
                }),
            };
            SurfaceReport {
                surface: id.clone(),
                source: resolved
                    .and_then(|surface| surface.source.as_ref())
                    .map(label),
                override_theme,
                host,
                capability: state,
                permissions,
                fallback,
            }
        })
        .collect()
}

/// Why an override surface that no layer provides could not be used.
fn unresolved_reason(plan: &ResolvedPlan, surface: &str) -> &'static str {
    plan.diagnostics
        .iter()
        .filter(|d| d.surface.as_deref() == Some(surface))
        .find_map(|d| match d.code {
            ResolveCode::ThemeUnavailable => Some("unavailable"),
            ResolveCode::ThemeMismatch => Some("mismatch"),
            ResolveCode::SurfaceNotProvided => Some("not-provided"),
            ResolveCode::SurfaceInvalid => Some("invalid"),
            _ => None,
        })
        .unwrap_or("unresolved")
}
