//! One release that is shown, read only from its verified files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use glint_platform::CapabilityId;
use glint_renderer::{AssetOrigin, AssetResponse, RefusalLog, RendererPolicy};
use glint_schema::{
    PackageKey, PackageOrigin, PackageRelease, Sha256Digest, ThemeManifest, TokenFile,
    parse_theme_manifest, parse_tokens,
};
use glint_sources::{LocalSource, PackageSource, StagedPackage, ThemeSource};
use glint_storage::GlintPaths;
use glint_surfaces::{SurfaceDefinition, surface_definitions};
use serde_json::Value;

use crate::PreviewError;

/// The default theme's archive, packed by `build.rs`.
const DEFAULT_THEME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/default-theme.glint"));
/// What a theme without tokens of its own gets.
const DEFAULT_TOKENS: &str = include_str!("../../../themes/default/theme/tokens.json");
/// Which files each built page loads (`glint theme build`).
const ENTRYPOINTS: &str = "dist/entrypoints.json";

/// A release that can be shown.
pub struct Theme {
    pub(crate) release: PackageRelease,
    pub(crate) manifest: ThemeManifest,
    manifest_text: String,
    pub(crate) surfaces: Vec<SurfaceDefinition>,
    pub(crate) tokens: TokenFile,
    policy: RendererPolicy,
    /// What makes each surface look as it does, by surface ID.
    fingerprints: BTreeMap<String, String>,
    /// Holds the files of a package that is not installed.
    _staged: Option<StagedPackage>,
}

fn content(message: impl ToString) -> PreviewError {
    PreviewError::Content(message.to_string())
}

impl Theme {
    /// An installed release, by the installer's `digest` and `origin`. Neither
    /// the database nor the core is asked: the digest names the store entry, and
    /// everything in it is checked against it.
    ///
    /// # Errors
    ///
    /// [`PreviewError::Release`] or [`PreviewError::Content`].
    pub fn installed(
        paths: &GlintPaths,
        digest: &str,
        origin: PackageOrigin,
    ) -> Result<Self, PreviewError> {
        // Also keeps anything but a digest from becoming a path.
        let release_digest = Sha256Digest::parse(&format!("sha256:{digest}")).map_err(content)?;
        let entry = paths.store_dir().join(digest);
        let files = AssetOrigin::open(digest, &entry.join("source.glint"), entry.join("root"))
            .map_err(PreviewError::Release)?;
        Self::new(files, release_digest, origin, None)
    }

    /// A package that was read and validated but not installed. Its files stay
    /// until this is dropped.
    ///
    /// # Errors
    ///
    /// As [`installed`](Self::installed).
    pub fn staged(staged: StagedPackage) -> Result<Self, PreviewError> {
        let digest = staged.candidate.sha256_hex();
        let files = AssetOrigin::open(
            &digest,
            &staged.candidate.source_copy,
            &staged.candidate.extracted_root,
        )
        .map_err(PreviewError::Release)?;
        let digest = Sha256Digest::parse(&format!("sha256:{digest}")).map_err(content)?;
        Self::new(files, digest, PackageOrigin::local(), Some(staged))
    }

    /// The default theme that comes with Glint, unpacked below `folder`.
    pub(crate) fn bundled(folder: &Path) -> Result<Self, PreviewError> {
        let archive = folder.join("default.glint");
        std::fs::write(&archive, DEFAULT_THEME)?;
        let staging = folder.join("default");
        std::fs::create_dir(&staging)?;
        let staged = LocalSource::new()
            .stage(&ThemeSource::LocalArchive { path: archive }, &staging)
            .map_err(PreviewError::DefaultTheme)?;
        Self::staged(staged)
    }

    fn new(
        files: AssetOrigin,
        digest: Sha256Digest,
        origin: PackageOrigin,
        staged: Option<StagedPackage>,
    ) -> Result<Self, PreviewError> {
        let manifest_text =
            read(&files, "glint.json").ok_or_else(|| content("there is no glint.json"))?;
        let manifest = parse_theme_manifest(&manifest_text).map_err(content)?;
        let surfaces = surface_definitions(&manifest).map_err(content)?;
        let tokens = match &manifest.tokens {
            Some(path) => read(&files, path).ok_or_else(|| content("there is no tokens file"))?,
            None => DEFAULT_TOKENS.to_owned(),
        };
        let key = PackageKey::new(manifest.kind, &manifest.id).map_err(content)?;
        let release = PackageRelease::new(key, origin, manifest.version.clone(), digest);
        Ok(Self {
            release,
            fingerprints: fingerprints(&files, &manifest, &surfaces, &tokens),
            tokens: parse_tokens(&tokens).map_err(content)?,
            manifest,
            manifest_text,
            surfaces,
            policy: RendererPolicy::new(files),
            _staged: staged,
        })
    }

    /// The `glint.json` that this was read from.
    pub fn manifest_text(&self) -> &str {
        &self.manifest_text
    }

    /// Name and version, for people.
    pub fn title(&self) -> String {
        format!("{} {}", self.manifest.name, self.manifest.version)
    }

    /// The host name of its origin: `p` and half of the digest.
    pub(crate) fn host(&self) -> &str {
        self.policy
            .origin()
            .base_url()
            .trim_start_matches("glint://")
            .trim_end_matches('/')
    }

    /// The path of a packaged file, as it stands in a URL.
    pub(crate) fn path(&self, file: &str) -> String {
        let origin = self.policy.origin();
        origin.url(file).map_or_else(String::new, |url| {
            url.trim_start_matches(origin.base_url()).to_owned()
        })
    }

    pub(crate) fn respond(&mut self, path: &str) -> AssetResponse {
        let url = format!("{}{path}", self.policy.origin().base_url());
        self.policy.respond("GET", &url)
    }

    /// The reports of the engine come from the page and are only notes.
    pub(crate) fn observe(&mut self, message: &str) -> bool {
        self.policy.observe_message(message)
    }

    pub(crate) fn refusals(&self) -> &RefusalLog {
        self.policy.log()
    }

    pub(crate) fn fingerprint(&self, surface: &str) -> &str {
        self.fingerprints.get(surface).map_or("", String::as_str)
    }

    /// Every capability the manifest names, required or optional.
    pub(crate) fn declared(&self) -> BTreeSet<CapabilityId> {
        self.manifest
            .required_capabilities
            .iter()
            .chain(&self.manifest.optional_capabilities)
            .filter_map(|id| CapabilityId::parse(id).ok())
            .collect()
    }
}

fn read(files: &AssetOrigin, path: &str) -> Option<String> {
    let answer = files.respond("GET", &files.url(path)?);
    String::from_utf8(answer.body)
        .ok()
        .filter(|_| answer.status == 200)
}

/// A text per surface that differs when anything the surface shows does: its
/// definition, what the theme declares, its tokens and the files that it loads.
/// A built page lists them. For a page written by hand, every file counts that is
/// not another surface's page.
fn fingerprints(
    files: &AssetOrigin,
    manifest: &ThemeManifest,
    surfaces: &[SurfaceDefinition],
    tokens: &str,
) -> BTreeMap<String, String> {
    let digests: BTreeMap<&str, &[u8; 32]> = files.digests().collect();
    let entrypoints: Value = read(files, ENTRYPOINTS)
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let pages: BTreeSet<&str> = surfaces.iter().map(|s| s.entrypoint.as_str()).collect();
    surfaces
        .iter()
        .map(|surface| {
            let listed = entrypoints["entrypoints"][&surface.id]["files"].as_array();
            let loaded: Vec<&str> = match listed {
                Some(listed) => listed.iter().filter_map(Value::as_str).collect(),
                None => digests
                    .keys()
                    .copied()
                    .filter(|name| {
                        *name == surface.entrypoint
                            || !(pages.contains(name)
                                || *name == "glint.json"
                                || *name == ENTRYPOINTS)
                    })
                    .collect(),
            };
            let mut text = format!(
                "{surface:?}\n{:?}\n{:?}\n{tokens}\n",
                manifest.required_capabilities, manifest.optional_capabilities
            );
            for name in loaded {
                let _ = writeln!(text, "{name} {:?}", digests.get(name));
            }
            (surface.id.clone(), text)
        })
        .collect()
}
