//! `theme.storage`: a few settings per package in Glint's database (SDK-005).

use glint_schema::PackageRelease;
use glint_storage::Storage;
use glint_storage::rusqlite::{OptionalExtension, params};

use super::methods::Setting;
use super::{BridgeError, BridgeErrorKind};

/// The most keys one package keeps.
pub const MAX_SETTINGS: u32 = 128;

/// The settings of all packages. Every call names the release the core bound the
/// page to, so no theme can reach the settings of another.
pub struct SettingsStore {
    storage: Storage,
}

impl SettingsStore {
    /// Over an open state database.
    pub fn new(storage: Storage) -> Self {
        Self { storage }
    }

    pub(super) fn get(
        &self,
        release: &PackageRelease,
        key: &str,
    ) -> Result<Option<Setting>, BridgeError> {
        let (kind, id, origin) = identity(release);
        let text: Option<String> = self
            .storage
            .connection()
            .query_row(
                "SELECT value FROM theme_settings
                  WHERE kind = ?1 AND package_id = ?2 AND origin = ?3 AND key = ?4",
                params![kind, id, origin, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| no_database())?;
        // A value that is not a setting any more counts as none.
        Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub(super) fn set(
        &self,
        release: &PackageRelease,
        key: &str,
        value: &Setting,
    ) -> Result<(), BridgeError> {
        let (kind, id, origin) = identity(release);
        // One statement, so two writers cannot pass the limit together.
        let stored = self
            .storage
            .connection()
            .execute(
                "INSERT INTO theme_settings (kind, package_id, origin, key, value)
                 SELECT ?1, ?2, ?3, ?4, ?5
                  WHERE (SELECT count(*) FROM theme_settings
                          WHERE kind = ?1 AND package_id = ?2 AND origin = ?3
                            AND key <> ?4) < ?6
                 ON CONFLICT DO UPDATE SET value = excluded.value",
                params![
                    kind,
                    id,
                    origin,
                    key,
                    value.json().to_string(),
                    MAX_SETTINGS
                ],
            )
            .map_err(|_| no_database())?;
        if stored == 0 {
            return Err(BridgeError::new(
                BridgeErrorKind::Failure,
                format!("a theme keeps at most {MAX_SETTINGS} settings"),
            ));
        }
        Ok(())
    }
}

fn identity(release: &PackageRelease) -> (&'static str, &str, &str) {
    let key = &release.key;
    (key.kind().as_str(), key.id(), release.origin.as_str())
}

fn no_database() -> BridgeError {
    BridgeError::new(
        BridgeErrorKind::Failure,
        "Glint could not reach its database",
    )
}
