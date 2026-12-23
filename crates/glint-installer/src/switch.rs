//! Moving profiles from one release of a theme to another (INS-008).
//!
//! An update never changes an installed release: the newer one is installed
//! beside it, and the profiles that use the old one are locked to the new one
//! in one transaction. The old release stays in the store and `theme_updates`
//! remembers it, so that going back is the same switch the other way.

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
        store_switch(&tx, switch, &changed)?;
        tx.commit()
            .map_err(InstallError::db("commit release switch"))?;
        self.fault(FaultPoint::ActivateBeforeFiles)?;
        Ok(changed
            .iter()
            .flat_map(|documents| self.mirror_activation(documents.profile_id()))
            .collect())
    }

    /// The last update of the theme `query` names (`ID`, `ID@VERSION` or a
    /// digest of the newer release): the newer release and the one it
    /// replaced. `None` when nothing was updated, or one of them was removed.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn last_update(
        &self,
        query: &str,
    ) -> Result<Option<(InstalledPackage, InstalledPackage)>, InstallError> {
        let (id, version) = match query.split_once('@') {
            Some((id, version)) => (id, Some(version)),
            None => (query, None),
        };
        let digests: Option<(String, String)> = self
            .storage()
            .connection()
            .query_row(
                "SELECT u.digest, u.replaced_digest
                   FROM theme_updates u JOIN packages p ON p.digest = u.digest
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
        Ok(self.package(&newer)?.zip(self.package(&replaced)?))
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

/// Store the changed profiles and what replaced what, inside the caller's
/// transaction. Going back to the replaced release forgets the update.
pub(crate) fn store_switch(
    conn: &Connection,
    switch: &ReleaseSwitch,
    changed: &[Documents],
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
    if undone == 0 {
        conn.execute(
            "INSERT OR REPLACE INTO theme_updates (digest, replaced_digest, updated_at)
                  VALUES (?1, ?2, ?3)",
            params![switch.to, switch.from, unix_now()],
        )
        .map_err(InstallError::db("remember the replaced release"))?;
    }
    Ok(())
}
