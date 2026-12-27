//! The release behind each surface's page (WIN-004): its files, what its
//! manifest declares, what the user allowed and its design tokens.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glint_installer::{Installer, store_digest};
use glint_platform::CapabilityId;
use glint_profiles::{Layer, ResolvedPlan, ThemeInput, ThemeSet};
use glint_schema::{PackageRelease, TokenFile};
use glint_surfaces::{ContentSource, SurfaceContent};

use crate::error::DaemonError;
use crate::operations::BUNDLED_DEFAULT_THEME;

/// One content per release that supplies a surface of `plan`, by store digest.
/// `installed` has the store and the loaded releases; without it only the
/// bundled default theme is there.
pub(crate) fn collect(
    plan: &ResolvedPlan,
    default_theme: &ThemeInput,
    installed: Option<(&Installer, &ThemeSet)>,
    grants: &BTreeMap<String, BTreeSet<String>>,
) -> Result<BTreeMap<String, Arc<SurfaceContent>>, DaemonError> {
    let own = store_digest(&default_theme.release.digest);
    let mut contents = BTreeMap::new();
    for surface in plan.surfaces.values() {
        let digest = store_digest(&surface.theme.digest);
        if contents.contains_key(digest) {
            continue;
        }
        let found = if digest == own {
            let source = ContentSource::Bundled(BUNDLED_DEFAULT_THEME.archive());
            Some((default_theme, source))
        } else {
            installed_source(installed, &surface.theme)?
        };
        if let Some((theme, source)) = found {
            let content = content(plan, theme, default_theme, source, grants.get(digest));
            contents.insert(digest.to_owned(), Arc::new(content));
        }
    }
    Ok(contents)
}

fn installed_source<'a>(
    installed: Option<(&Installer, &'a ThemeSet)>,
    release: &PackageRelease,
) -> Result<Option<(&'a ThemeInput, ContentSource)>, DaemonError> {
    let Some((installer, themes)) = installed else {
        return Ok(None);
    };
    let Some(theme) = themes.themes().find(|theme| theme.release == *release) else {
        return Ok(None);
    };
    let package = installer.package(store_digest(&release.digest))?;
    Ok(package.map(|package| {
        let source = ContentSource::Installed {
            archive: package.archive_path,
            root: package.path,
        };
        (theme, source)
    }))
}

fn content(
    plan: &ResolvedPlan,
    theme: &ThemeInput,
    default_theme: &ThemeInput,
    source: ContentSource,
    granted: Option<&BTreeSet<String>>,
) -> SurfaceContent {
    let manifest = &theme.manifest;
    let declared: BTreeSet<CapabilityId> = manifest
        .required_capabilities
        .iter()
        .chain(&manifest.optional_capabilities)
        .filter_map(|id| CapabilityId::parse(id).ok())
        .collect();
    let granted = match &source {
        // The default theme is part of Glint, so the user need not allow it.
        ContentSource::Bundled(_) => declared.clone(),
        ContentSource::Installed { .. } => declared
            .iter()
            .filter(|id| granted.is_some_and(|granted| granted.contains(id.as_str())))
            .cloned()
            .collect(),
    };
    let tokens = theme
        .tokens
        .as_ref()
        .or(default_theme.tokens.as_ref())
        .map(|tokens| with_overrides(tokens.clone(), plan))
        .expect("the bundled default theme has tokens");
    SurfaceContent {
        release: theme.release.clone(),
        name: manifest.name.clone(),
        source,
        surfaces: manifest.surfaces.keys().cloned().collect(),
        declared,
        granted,
        tokens,
    }
}

/// The values that the user's profile replaces.
fn with_overrides(mut tokens: TokenFile, plan: &ResolvedPlan) -> TokenFile {
    for (name, token) in plan
        .tokens
        .iter()
        .filter(|(_, token)| token.layer == Layer::User)
    {
        match tokens.colors.get_mut(&plan.color_scheme) {
            Some(colors) if colors.contains_key(name) => {
                colors.insert(name.clone(), token.value.clone());
            }
            _ => {
                tokens.values.insert(name.clone(), token.value.clone());
            }
        }
    }
    tokens
}
