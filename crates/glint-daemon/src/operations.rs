//! Typed theme operations on the daemon's installer (CLI-006).
//!
//! While the core runs, the daemon holds the installer lock, so a client
//! (the CLI, the manager) cannot open the store itself. It asks the core
//! over IPC instead, and the core runs the request here, on the only
//! holder of the installer: the single-writer rule holds for every client.
//! Each operation is exactly what the offline CLI does with its own
//! installer (`apps/cli/src/commands/theme.rs`), so both paths produce the
//! same state.

use std::path::{Path, PathBuf};

use glint_installer::{
    Activated, ApplyError, BundledTheme, ExportedPackage, Imported, InstallError, InstalledPackage,
    Installer, NativeAdapter, RollbackReport,
};
use glint_platform::{
    ActivationRefusal, ActivationReport, CapabilitySnapshot, evaluate_manifest, gate_activation,
};
use glint_schema::parse_theme_manifest;
use glint_sources::{LocalSource, PackageSource, ThemeSource};
use glint_storage::ActiveTheme;

use crate::daemon::{BUNDLED_DEFAULT_MANIFEST, HEADLESS_ADAPTER, read_manifest};
use crate::error::DaemonError;

/// The bundled default theme archive, packed from `themes/default` at build
/// time (`build.rs`), for `theme-use default` and `safe-mode`.
pub const BUNDLED_DEFAULT_THEME: BundledTheme = BundledTheme::new(include_bytes!(concat!(
    env!("OUT_DIR"),
    "/default-theme.glint"
)));

/// One theme operation a client asked the core for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThemeOperation {
    /// Every installed release and the active profile.
    List,
    /// Stage the archive or directory at `path` (absolute) and install it
    /// without activating.
    Import {
        /// Absolute path of a `.glint` or a theme directory.
        path: PathBuf,
    },
    /// Activate an installed release (`default`: the bundled theme).
    Use {
        /// `ID`, `ID@VERSION`, a digest or `default`.
        theme: String,
    },
    /// Remove a release no profile uses.
    Remove {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
    },
    /// Export a release to `destination` (absolute).
    Export {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Absolute path of the archive to write.
        destination: PathBuf,
    },
    /// Activate the bundled default theme in the `safe-mode` profile.
    SafeMode,
    /// Roll back an interrupted apply ([`recover_apply`]).
    RecoverApply,
}

impl ThemeOperation {
    /// A short stable name (`theme-use`, `safe-mode`, ...).
    pub const fn name(&self) -> &'static str {
        match self {
            ThemeOperation::List => "theme-list",
            ThemeOperation::Import { .. } => "theme-import",
            ThemeOperation::Use { .. } => "theme-use",
            ThemeOperation::Remove { .. } => "theme-remove",
            ThemeOperation::Export { .. } => "theme-export",
            ThemeOperation::SafeMode => "safe-mode",
            ThemeOperation::RecoverApply => "recover-apply",
        }
    }

    /// True when the operation can change the store or the active theme.
    pub const fn changes_state(&self) -> bool {
        matches!(
            self,
            ThemeOperation::Import { .. }
                | ThemeOperation::Use { .. }
                | ThemeOperation::Remove { .. }
                | ThemeOperation::SafeMode
                | ThemeOperation::RecoverApply
        )
    }
}

/// What a theme operation did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThemeOutcome {
    /// For [`ThemeOperation::List`].
    Listed {
        /// Installed releases.
        packages: Vec<InstalledPackage>,
        /// The active profile.
        active: Option<ActiveTheme>,
    },
    /// For [`ThemeOperation::Import`].
    Imported {
        /// The installed release.
        imported: Imported,
        /// Informational only: import never activates or grants a capability.
        advisory: Result<ActivationReport, ActivationRefusal>,
        /// The active profile (unchanged by an import).
        active: Option<ActiveTheme>,
    },
    /// For [`ThemeOperation::Use`] and [`ThemeOperation::SafeMode`].
    Activated {
        /// The activation.
        activated: Activated,
        /// The exact preflight verdict that authorized the write.
        report: ActivationReport,
        /// Activated in the `safe-mode` profile.
        safe_mode: bool,
    },
    /// For [`ThemeOperation::Remove`].
    Removed {
        /// The removed release.
        package: InstalledPackage,
    },
    /// For [`ThemeOperation::Export`].
    Exported {
        /// The written archive.
        exported: ExportedPackage,
    },
    /// For [`ThemeOperation::RecoverApply`].
    Recovered {
        /// What was restored; `None` when no apply was interrupted.
        rollback: Option<RollbackReport>,
        /// The active profile, which the interrupted apply never changed.
        active: Option<ActiveTheme>,
    },
}

/// Accept the recovery startup offers for an interrupted apply (INS-005):
/// restore every native preference it may have changed, as far as `adapters`
/// can, and clear its journal, so that themes can be changed again. `None`
/// when no apply was interrupted.
///
/// # Errors
///
/// [`DaemonError::Apply`] with [`ApplyError::RecoveryIncomplete`] when
/// something could not be restored; its report says what. The journal is
/// cleared then too: nothing here could do better on another try.
/// [`DaemonError::Operation`] when the state database failed; the journal is
/// kept.
pub fn recover_apply(
    installer: &mut Installer,
    adapters: &mut [Box<dyn NativeAdapter>],
) -> Result<Option<RollbackReport>, DaemonError> {
    let rollback = installer
        .recover_apply(adapters)
        .map_err(DaemonError::Operation)?;
    match rollback {
        Some(rollback) if !rollback.is_complete() => Err(DaemonError::Apply(Box::new(
            ApplyError::RecoveryIncomplete {
                rollback: Box::new(rollback),
            },
        ))),
        rollback => Ok(rollback),
    }
}

fn absolute(path: &Path, what: &'static str) -> Result<(), DaemonError> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(DaemonError::InvalidRequest(format!(
            "{what} must be an absolute path, got {}",
            path.display()
        )))
    }
}

/// Which user-requested activation to perform.
#[derive(Debug, Clone, Copy)]
pub enum ActivationTarget<'a> {
    /// A digest, installed release, or the official default alias.
    Use(&'a str),
    /// Explicitly enter the bundled recovery profile.
    SafeMode,
}

impl ActivationTarget<'_> {
    /// Run offline with no discovered capabilities, never guessed capabilities.
    pub fn offline(
        self,
        installer: &mut Installer,
    ) -> Result<(Activated, ActivationReport), DaemonError> {
        self.activate(installer, &CapabilitySnapshot::empty(HEADLESS_ADAPTER))
    }

    fn activate(
        self,
        installer: &mut Installer,
        snapshot: &CapabilitySnapshot,
    ) -> Result<(Activated, ActivationReport), DaemonError> {
        let installed = match self {
            Self::Use(query)
                if query != glint_installer::DEFAULT_ALIAS
                    && query != glint_installer::DEFAULT_THEME_ID =>
            {
                Some(installer.find(query).map_err(DaemonError::Operation)?)
            }
            _ => None,
        };
        let manifest = match &installed {
            Some(package) => {
                let path = package.path.join("glint.json");
                read_manifest(&path).map_err(|source| {
                    DaemonError::Operation(if source.kind() == std::io::ErrorKind::InvalidData {
                        InstallError::StoreCorrupt {
                            digest: package.digest.clone(),
                            reason: "unusable installed manifest",
                        }
                    } else {
                        InstallError::Io {
                            context: "read installed manifest",
                            path,
                            source,
                        }
                    })
                })?
            }
            None => parse_theme_manifest(BUNDLED_DEFAULT_MANIFEST)
                .map_err(|error| DaemonError::DefaultThemeInvalid(error.to_string()))?,
        };
        // No installer mutation (not even installing the bundled default) before
        // the gate passes. No fallback is substituted for the requested release.
        gate_activation(&manifest, snapshot, |report| {
            let activated = match self {
                Self::SafeMode => installer.safe_mode(&BUNDLED_DEFAULT_THEME),
                Self::Use(_) => {
                    let package = match installed {
                        Some(package) => package,
                        None => installer.ensure_bundled(&BUNDLED_DEFAULT_THEME)?,
                    };
                    installer.use_theme(&package.digest)
                }
            }?;
            Ok((activated, report.clone()))
        })
        .map_err(|refusal| DaemonError::ActivationRefused(Box::new(refusal)))?
        .map_err(DaemonError::Operation)
    }

    fn outcome(
        self,
        installer: &mut Installer,
        snapshot: &CapabilitySnapshot,
    ) -> Result<ThemeOutcome, DaemonError> {
        let (activated, report) = self.activate(installer, snapshot)?;
        Ok(ThemeOutcome::Activated {
            activated,
            report,
            safe_mode: matches!(self, Self::SafeMode),
        })
    }
}

/// Run on the daemon's installer using its latest discovered capabilities.
pub(crate) fn run(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    adapters: &mut [Box<dyn NativeAdapter>],
    operation: ThemeOperation,
) -> Result<ThemeOutcome, DaemonError> {
    match operation {
        ThemeOperation::List => Ok(ThemeOutcome::Listed {
            packages: installer.installed()?,
            active: installer.active_theme()?,
        }),
        ThemeOperation::Import { path } => {
            absolute(&path, "the package path")?;
            let source = if path.is_dir() {
                ThemeSource::LocalDirectory { path }
            } else {
                ThemeSource::LocalArchive { path }
            };
            let staged = LocalSource::new()
                .stage(&source, &installer.staging_root())
                .map_err(DaemonError::Source)?;
            let advisory = evaluate_manifest(&staged.candidate.manifest, snapshot);
            let imported =
                installer.import(staged.candidate, staged.origin, &BUNDLED_DEFAULT_THEME)?;
            Ok(ThemeOutcome::Imported {
                imported,
                advisory,
                active: installer.active_theme()?,
            })
        }
        ThemeOperation::Use { theme } => ActivationTarget::Use(&theme).outcome(installer, snapshot),
        ThemeOperation::Remove { theme } => {
            let package = installer.find(&theme)?;
            installer.remove(&package.digest)?;
            Ok(ThemeOutcome::Removed { package })
        }
        ThemeOperation::Export { theme, destination } => {
            absolute(&destination, "the export destination")?;
            let package = installer.find(&theme)?;
            Ok(ThemeOutcome::Exported {
                exported: installer.export(&package.digest, &destination)?,
            })
        }
        ThemeOperation::SafeMode => ActivationTarget::SafeMode.outcome(installer, snapshot),
        ThemeOperation::RecoverApply => Ok(ThemeOutcome::Recovered {
            rollback: recover_apply(installer, adapters)?,
            active: installer.active_theme()?,
        }),
    }
}
