//! `Installer::export_profile` (PRF-006): write a profile to a package that
//! somebody else can be given.
//!
//! # What goes in
//!
//! The profile, its lock, and nothing else unless the caller names it: themes
//! are referenced by the lock (ID, version, origin and digest). A theme is
//! embedded only when the user agreed to exactly that release
//! ([`Installer::export_profile`]'s `embed`) and its license lets anyone pass
//! it on ([`glint_schema::is_redistributable`]). The bundled default theme is
//! part of Glint and never embedded.
//!
//! # What stays out
//!
//! Everything that is only valid here
//! ([`Profile::local_only_refs`](glint_schema::Profile::local_only_refs)): the path
//! of the user's own wallpaper file and settings for monitors by their
//! hardware name. The origin of a locally imported theme is only `local`. The
//! provenance records with source paths, the state database and its grants are
//! never read into the package.

use std::fs;
use std::path::{Path, PathBuf};

use glint_package::{PackageLimits, pack_profile};
use glint_schema::{
    MAX_MANIFEST_BYTES, PackageRelease, ProfileLock, is_redistributable, parse_theme_manifest,
    verify_profile_lock,
};

use crate::bundled::is_bundled;
use crate::error::InstallError;
use crate::install::{InstalledPackage, Installer};
use crate::profile::store_digest;

/// A theme of an exported profile.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileExportTheme {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Store digest.
    pub digest: String,
    /// The license its manifest names.
    pub license: String,
    /// Whether that license lets it be embedded.
    pub redistributable: bool,
    /// It is the default theme, which is part of Glint.
    pub bundled: bool,
    /// The package has a full copy of it.
    pub embedded: bool,
}

/// The written profile package.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileExportArchive {
    /// Where it is.
    pub path: PathBuf,
    /// Its lowercase hex SHA-256.
    pub sha256: String,
    /// Its size in bytes.
    pub size: u64,
}

/// The result of [`Installer::export_profile`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileExport {
    /// The profile's ID.
    pub profile_id: String,
    /// Every theme it uses.
    pub themes: Vec<ProfileExportTheme>,
    /// JSON Pointers of the values of `profile.json` that were left out.
    pub removed: Vec<String>,
    /// The package; `None` when only asked what it would be.
    pub archive: Option<ProfileExportArchive>,
}

impl Installer {
    /// Export the profile `profile_id` to `dest`, replacing an existing file,
    /// with full copies of the releases `embed` (store digests). Without
    /// `dest` nothing is written and the result says what the package would
    /// be. See the [module docs](self) for what is and is not included.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::EmbedRefused`](crate::ErrorCode::EmbedRefused) for a theme
    /// that may not be passed on, or is part of Glint;
    /// [`ErrorCode::ProfileNotFound`](crate::ErrorCode::ProfileNotFound);
    /// [`ErrorCode::ProfileInvalid`](crate::ErrorCode::ProfileInvalid) when it
    /// was edited after it was locked, or does not use a theme in `embed`;
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled) or
    /// [`ErrorCode::StoreCorrupt`](crate::ErrorCode::StoreCorrupt) for one of
    /// its themes; I/O errors. On an error `dest` is untouched.
    pub fn export_profile(
        &self,
        profile_id: &str,
        embed: &[String],
        dest: Option<&Path>,
    ) -> Result<ProfileExport, InstallError> {
        let stored = self
            .profiles()?
            .into_iter()
            .find(|stored| stored.profile.id == profile_id)
            .ok_or_else(|| InstallError::ProfileNotFound(profile_id.to_owned()))?;
        let removed = stored
            .profile
            .local_only_refs()
            .into_iter()
            .map(|local| local.pointer)
            .collect();
        let profile = stored.profile.without_local_only();
        let lock = ProfileLock::new(profile_id, stored.locked)
            .map_err(|error| InstallError::ProfileInvalid(error.to_string()))?;
        if let Some(problem) = verify_profile_lock(&profile, &lock).first() {
            return Err(InstallError::ProfileInvalid(format!(
                "profile {profile_id:?} was edited after its themes were locked ({}); use it once, \
                 or change a surface, then export it",
                problem.message
            )));
        }

        let mut themes = Vec::new();
        let mut archives = Vec::new();
        for release in &lock.packages {
            let (theme, package) = self.theme_to_export(release, embed)?;
            if theme.embedded {
                self.verify(&package.digest)?;
                archives.push((release.digest.clone(), package.archive_path));
            }
            themes.push(theme);
        }
        if let Some(other) = embed
            .iter()
            .find(|digest| !themes.iter().any(|theme| theme.digest == **digest))
        {
            return Err(InstallError::ProfileInvalid(format!(
                "profile {profile_id:?} does not use the theme {other}"
            )));
        }

        let archive = dest
            .map(|dest| {
                if dest.file_name().is_none() || fs::metadata(dest).is_ok_and(|meta| meta.is_dir())
                {
                    return Err(InstallError::ExportDestinationInvalid(dest.to_path_buf()));
                }
                let packed =
                    pack_profile(&profile, &lock, &archives, dest, &PackageLimits::default())
                        .map_err(InstallError::Export)?;
                Ok(ProfileExportArchive {
                    path: dest.to_path_buf(),
                    sha256: packed.sha256_hex(),
                    size: packed.size,
                })
            })
            .transpose()?;
        Ok(ProfileExport {
            profile_id: profile_id.to_owned(),
            themes,
            removed,
            archive,
        })
    }

    /// The installed release a lock entry names, and whether it is to be
    /// embedded, which its license must allow.
    fn theme_to_export(
        &self,
        release: &PackageRelease,
        embed: &[String],
    ) -> Result<(ProfileExportTheme, InstalledPackage), InstallError> {
        let digest = store_digest(&release.digest);
        let package = self
            .package(digest)?
            .ok_or_else(|| InstallError::NotInstalled(digest.to_owned()))?;
        let path = package.path.join("glint.json");
        let corrupt = |reason| InstallError::StoreCorrupt {
            digest: digest.to_owned(),
            reason,
        };
        let size = fs::metadata(&path)
            .map_err(InstallError::io("read theme manifest", &path))?
            .len();
        if size > MAX_MANIFEST_BYTES as u64 {
            return Err(corrupt("the theme's manifest was changed"));
        }
        let text =
            fs::read_to_string(&path).map_err(InstallError::io("read theme manifest", &path))?;
        let license = parse_theme_manifest(&text)
            .map_err(|_| corrupt("the theme's manifest was changed"))?
            .license;
        let theme = ProfileExportTheme {
            id: package.id.clone(),
            version: package.version.clone(),
            digest: digest.to_owned(),
            redistributable: is_redistributable(&license),
            license,
            bundled: is_bundled(&package),
            embedded: embed.iter().any(|wanted| wanted == digest),
        };
        if theme.embedded && (theme.bundled || !theme.redistributable) {
            return Err(InstallError::EmbedRefused {
                theme: format!("{} {}", theme.id, theme.version),
                license: (!theme.bundled).then_some(theme.license),
            });
        }
        Ok((theme, package))
    }
}
