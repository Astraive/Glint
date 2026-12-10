use super::{GrantTarget, PermissionError};
use glint_storage::{
    Storage,
    rusqlite::{Connection, TransactionBehavior, params, params_from_iter},
    validate_profile_id,
};
use std::collections::BTreeSet;

fn fresh(storage: &mut Storage) -> Result<&mut Connection, PermissionError> {
    let conn = storage.connection_mut();
    if !conn.is_autocommit() {
        return Err(PermissionError::OpenTransaction);
    }
    Ok(conn)
}

impl GrantTarget {
    fn scope<'s>(&'s self, profile: &'s str) -> [&'s str; 6] {
        [
            &self.digest,
            &self.kind,
            &self.id,
            self.origin.as_str(),
            &self.version,
            profile,
        ]
    }

    /// Check the capability hardcoded by the trusted host method, never an ID
    /// selected by a renderer. Both the verified manifest and the live
    /// profile/release grant must allow it. Takes exclusive access to exclude
    /// live cursors on this connection. This check is not an OS authorization.
    pub fn check_method(
        &self,
        storage: &mut Storage,
        profile: &str,
        capability: &str,
    ) -> Result<(), PermissionError> {
        let id = self.require_declaration(capability)?;
        validate_profile_id(profile).map_err(PermissionError::Storage)?;
        let conn = fresh(storage)?;
        let allowed: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM profile_grants g
           JOIN packages p USING (digest,kind,package_id,origin,version)
           JOIN profiles f USING (profile_id)
           WHERE g.digest=?1 AND g.kind=?2 AND g.package_id=?3 AND g.origin=?4
             AND g.version=?5 AND g.profile_id=?6 AND g.capability=?7)",
            params_from_iter(self.scope(profile).into_iter().chain([id])),
            |row| row.get(0),
        )?;
        if allowed {
            Ok(())
        } else {
            Err(PermissionError::Ungranted)
        }
    }

    /// Atomically replace the complete explicitly approved selection for
    /// this profile and installed release. An empty selection revokes all.
    /// Does not infer consent from required/optional declarations.
    pub fn record_consent(
        &self,
        storage: &mut Storage,
        profile: &str,
        approved: &[&str],
    ) -> Result<(), PermissionError> {
        validate_profile_id(profile).map_err(PermissionError::Storage)?;
        let ids = approved
            .iter()
            .map(|id| self.require_declaration(id))
            .collect::<Result<BTreeSet<_>, _>>()?;
        let conn = fresh(storage)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let scope = self.scope(profile);
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM packages p, profiles f
          WHERE p.digest=?1 AND p.kind=?2 AND p.package_id=?3 AND p.origin=?4
            AND p.version=?5 AND f.profile_id=?6)",
            scope,
            |row| row.get(0),
        )?;
        if !exists {
            return Err(PermissionError::MissingScope);
        }
        tx.execute(
            "DELETE FROM profile_grants WHERE digest=?1 AND profile_id=?2",
            params![self.digest, profile],
        )?;
        for id in ids {
            tx.execute("INSERT INTO profile_grants (digest,kind,package_id,origin,version,profile_id,capability)
                        VALUES (?1,?2,?3,?4,?5,?6,?7)",params_from_iter(scope.into_iter().chain([id])))?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Immediately revoke one exact grant without removing the package.
    /// Returns false if no matching row existed; other grants are untouched.
    pub fn revoke(
        &self,
        storage: &mut Storage,
        profile: &str,
        capability: &str,
    ) -> Result<bool, PermissionError> {
        let spec = glint_platform::registry::lookup(capability)
            .ok_or(PermissionError::UnknownCapability)?;
        validate_profile_id(profile).map_err(PermissionError::Storage)?;
        let conn = fresh(storage)?;
        let count = conn.execute(
            "DELETE FROM profile_grants WHERE digest=?1 AND kind=?2 AND package_id=?3
           AND origin=?4 AND version=?5 AND profile_id=?6 AND capability=?7",
            params_from_iter(self.scope(profile).into_iter().chain([spec.id])),
        )?;
        Ok(count != 0)
    }
}
