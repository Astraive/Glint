//! Moving profiles from one release of a theme to another (INS-008).
//!
//! An update never changes an installed release: the newer one is installed
//! beside it, and the profiles that use the old one are locked to the new one
//! in one transaction. The old release stays in the store and `theme_updates`
//! remembers it, so that going back is the same switch the other way.

use std::collections::BTreeSet;

use glint_schema::Profile;
use glint_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use glint_storage::unix_now;

use crate::error::InstallError;
use crate::fault::FaultPoint;
use crate::install::{InstalledPackage, Installer};
use crate::profile::{Documents, store_profile};

/// One installed release takes the place of another of the same theme.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseSwitch {
    /// Digest of the release that is replaced; it stays installed.
    pub from: String,
    /// Digest of the installed release that takes its place.
    pub to: String,
    /// The changed profiles that are not active, each with the digest of its
    /// base release.
    pub profiles: Vec<(Profile, String)>,
}

/// An update that can be taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LastUpdate {
    /// The release that took the place of the other one.
    pub newer: InstalledPackage,
    /// The release it replaced.
    pub replaced: InstalledPackage,
    /// The profiles that were moved from the one to the other.
    pub profiles: BTreeSet<String>,
}

impl Installer {
    /// Switch releases in profiles that are not active. When the active one
    /// changes too, [`ApplyPlan::switch`](crate::ApplyPlan::switch) moves all
    /// of them in one commit.
    ///
    /// Returns what there is to say about the profiles' files.
    ///
    /// # Errors
    ///
    /// As [`save_profile`](Self::save_profile). Nothing changed then.
    pub fn switch_release(&mut self, switch: &ReleaseSwitch) -> Result<Vec<String>, InstallError> {
        let changed = self.switched_documents(Some(switch))?;
        let tx = self
            .storage
            .connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(InstallError::db("begin release switch"))?;
        store_switch(&tx, switch, &changed, None)?;
        tx.commit()
            .map_err(InstallError::db("commit release switch"))?;
        self.fault(FaultPoint::ActivateBeforeFiles)?;
        Ok(changed
            .iter()
            .flat_map(|documents| self.mirror_activation(documents.profile_id()))
            .collect())
    }

    /// The last update of the theme `query` names (`ID`, `ID@VERSION` or a
    /// digest of the newer release). `None` when nothing was updated, no
    /// updated profile has the newer release any more, or the one it replaced
    /// was removed.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn last_update(&self, query: &str) -> Result<Option<LastUpdate>, InstallError> {
        let (id, version) = match query.split_once('@') {
            Some((id, version)) => (id, Some(version)),
            None => (query, None),
        };
        let conn = self.storage().connection();
        let digests: Option<(String, String)> = conn
            .query_row(
                "SELECT u.digest, u.replaced_digest
                   FROM theme_updates u
                   JOIN packages p ON p.digest = u.digest
                   JOIN install_locks l ON l.profile_id = u.profile_id AND l.digest = u.digest
                  WHERE p.digest = ?1 OR (p.package_id = ?2 AND p.version = ifnull(?3, p.version))
                  ORDER BY u.updated_at DESC, u.rowid DESC LIMIT 1",
                params![query.strip_prefix("sha256:").unwrap_or(query), id, version],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(InstallError::db("read the last update"))?;
        let Some((newer, replaced)) = digests else {
            return Ok(None);
        };
        let profiles = conn
            .prepare(
                "SELECT profile_id FROM theme_updates WHERE digest = ?1 AND replaced_digest = ?2",
            )
            .and_then(|mut stmt| {
                stmt.query_map([&newer, &replaced], |row| row.get(0))?
                    .collect::<Result<BTreeSet<String>, _>>()
            })
            .map_err(InstallError::db("read the last update"))?;
        Ok(self
            .package(&newer)?
            .zip(self.package(&replaced)?)
            .map(|(newer, replaced)| LastUpdate {
                newer,
                replaced,
                profiles,
            }))
    }

    /// The documents of the profiles a switch changes beside the active one,
    /// with their temporary files written.
    pub(crate) fn switched_documents(
        &self,
        switch: Option<&ReleaseSwitch>,
    ) -> Result<Vec<Documents>, InstallError> {
        switch
            .into_iter()
            .flat_map(|switch| &switch.profiles)
            .map(|(profile, base)| {
                let documents = self.documents(profile.clone(), &self.installed_base(base)?)?;
                self.stage_profile_files(&documents)?;
                Ok(documents)
            })
            .collect()
    }
}

/// Store the changed profiles and what replaced what in each of them and in the
/// profile `active`, inside the caller's transaction. Going back to the
/// replaced release forgets the update.
pub(crate) fn store_switch(
    conn: &Connection,
    switch: &ReleaseSwitch,
    changed: &[Documents],
    active: Option<&str>,
) -> Result<(), InstallError> {
    for documents in changed {
        store_profile(conn, documents)?;
    }
    let undone = conn
        .execute(
            "DELETE FROM theme_updates WHERE digest = ?1 AND replaced_digest = ?2",
            params![switch.from, switch.to],
        )
        .map_err(InstallError::db("forget the update"))?;
    if undone != 0 {
        return Ok(());
    }
    for profile_id in changed.iter().map(Documents::profile_id).chain(active) {
        conn.execute(
            "INSERT OR REPLACE INTO theme_updates (digest, profile_id, replaced_digest, updated_at)
                  VALUES (?1, ?2, ?3, ?4)",
            params![switch.to, profile_id, switch.from, unix_now()],
        )
        .map_err(InstallError::db("remember the replaced release"))?;
    }
    Ok(())
}
