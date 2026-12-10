//! Synthetic Glint-owned MIT test fixtures. No OS calls, native data, renderer or remote source.
use glint_package::{PackageCandidate, PackageLimits, inspect_archive_in, pack_directory};
use glint_permissions::{GrantTarget, PermissionError, UpdateReview};
use glint_schema::PackageOrigin;
use glint_storage::{GlintPaths, Storage, rusqlite::params};
use std::fs;

const READ: &str = "system.audio.read";
const WRITE: &str = "system.audio.write";
const PANEL: &str = "surface.panel";

struct Fixture {
    _tmp: tempfile::TempDir,
    paths: GlintPaths,
    db: Storage,
}
impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(tmp.path().join("state")).unwrap();
        let db = Storage::open(&paths).unwrap();
        db.connection()
            .execute_batch(
                "INSERT INTO profiles VALUES ('work','Work','',0,0),('home','Home','',0,0)",
            )
            .unwrap();
        Self {
            _tmp: tmp,
            paths,
            db,
        }
    }
    fn candidate(&self, id: &str, version: &str, req: &[&str], opt: &[&str]) -> PackageCandidate {
        let tmp = tempfile::tempdir_in(self._tmp.path()).unwrap();
        let src = tmp.path().join("src");
        fs::create_dir(&src).unwrap();
        let mut m: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/package-fixtures/manifests/valid/minimal.json"
        ))
        .unwrap();
        m["id"] = id.into();
        m["version"] = version.into();
        m["requiredCapabilities"] = serde_json::json!(req);
        m["optionalCapabilities"] = serde_json::json!(opt);
        fs::write(src.join("glint.json"), m.to_string()).unwrap();
        let archive = tmp.path().join("pkg.glint");
        pack_directory(&src, &archive).unwrap();
        inspect_archive_in(&archive, &PackageLimits::default(), self._tmp.path()).unwrap()
    }
    fn register(&self, c: &PackageCandidate, origin: &PackageOrigin) -> GrantTarget {
        self.db.connection().execute(
        "INSERT INTO packages (kind,package_id,version,origin,digest,store_name,archive_size,source_kind,source_locator,installed_at)
         VALUES ('theme',?1,?2,?3,?4,?4,1,'local-archive','fixture',0)",
          params![c.manifest.id,c.manifest.version.to_string(),origin.as_str(),c.sha256_hex()]).unwrap();
        GrantTarget::from_candidate(c, origin).unwrap()
    }
}

#[test]
fn declarations_and_exact_grants_are_independent_and_reads_never_approve_writes() {
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ], &[WRITE]);
    let g = f.register(&c, &PackageOrigin::local());
    assert!(matches!(
        g.check_method(&mut f.db, "work", READ),
        Err(PermissionError::Ungranted)
    ));
    g.record_consent(&mut f.db, "work", &[READ]).unwrap();
    g.check_method(&mut f.db, "work", READ).unwrap();
    assert!(matches!(
        g.check_method(&mut f.db, "work", WRITE),
        Err(PermissionError::Ungranted)
    ));
    assert!(matches!(
        g.check_method(&mut f.db, "home", READ),
        Err(PermissionError::Ungranted)
    ));
    assert!(matches!(
        g.check_method(&mut f.db, "work", "system.unknown.read"),
        Err(PermissionError::UnknownCapability)
    ));
    f.db.connection().execute("INSERT INTO profile_grants VALUES ('work',?1,'theme','dev.example.first','local','1.0.0',?2)",params![c.sha256_hex(),PANEL]).unwrap();
    assert!(matches!(
        g.check_method(&mut f.db, "work", PANEL),
        Err(PermissionError::Undeclared)
    ));
    assert!(matches!(
        g.record_consent(&mut f.db, "work", &[WRITE, PANEL]),
        Err(PermissionError::Undeclared)
    ));
    g.check_method(&mut f.db, "work", READ).unwrap();
    assert!(matches!(
        g.check_method(&mut f.db, "work", WRITE),
        Err(PermissionError::Ungranted)
    ));
}

#[test]
fn scoped_consent_persists_and_revocation_is_seen_by_an_existing_reader() {
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ], &[WRITE]);
    let g = f.register(&c, &PackageOrigin::local());
    g.record_consent(&mut f.db, "work", &[READ, WRITE]).unwrap();
    let mut reopened = Storage::open(&f.paths).unwrap();
    g.check_method(&mut reopened, "work", WRITE).unwrap();
    assert!(g.revoke(&mut f.db, "work", WRITE).unwrap());
    assert!(!g.revoke(&mut f.db, "work", WRITE).unwrap());
    assert!(matches!(
        g.check_method(&mut reopened, "work", WRITE),
        Err(PermissionError::Ungranted)
    ));
    g.check_method(&mut reopened, "work", READ).unwrap();
    g.record_consent(&mut f.db, "work", &[]).unwrap();
    assert!(matches!(
        g.check_method(&mut reopened, "work", READ),
        Err(PermissionError::Ungranted)
    ));
}

#[test]
fn update_only_reports_consent_never_copies_it_or_confuses_origins() {
    let mut f = Fixture::new();
    let local = PackageOrigin::local();
    let c = f.candidate("dev.example.first", "1.0.0", &[], &[READ]);
    let old = f.register(&c, &local);
    old.record_consent(&mut f.db, "work", &[READ]).unwrap();
    let c2 = f.candidate("dev.example.first", "1.0.1", &[READ], &[WRITE]);
    let new = f.register(&c2, &local);
    assert_eq!(
        old.review_update(&new),
        UpdateReview::Reconsent(vec![READ, WRITE])
    );
    assert_eq!(new.review_update(&old), UpdateReview::NoExpansion);
    for id in [READ, WRITE] {
        assert!(matches!(
            new.check_method(&mut f.db, "work", id),
            Err(PermissionError::Ungranted)
        ));
    }
    let other = GrantTarget::from_candidate(
        &c,
        &PackageOrigin::registry("https://example.invalid/index").unwrap(),
    )
    .unwrap();
    assert_eq!(
        old.review_update(&other),
        UpdateReview::DifferentInstallation
    );
    assert!(other.check_method(&mut f.db, "work", READ).is_err());
    assert!(matches!(
        other.record_consent(&mut f.db, "work", &[READ]),
        Err(PermissionError::MissingScope)
    ));
    let diff = f.candidate("dev.example.first", "1.0.0", &[READ], &[PANEL]);
    let same_version = f.register(&diff, &local);
    assert!(matches!(
        same_version.check_method(&mut f.db, "work", READ),
        Err(PermissionError::Ungranted)
    ));
    let other_id = f.candidate("dev.example.second", "1.0.0", &[READ], &[]);
    let other_id = f.register(&other_id, &local);
    assert_eq!(
        old.review_update(&other_id),
        UpdateReview::DifferentInstallation
    );
    assert!(matches!(
        other_id.check_method(&mut f.db, "work", READ),
        Err(PermissionError::Ungranted)
    ));
    assert!(matches!(
        old.record_consent(&mut f.db, "missing", &[READ]),
        Err(PermissionError::MissingScope)
    ));
}

#[test]
fn failed_consent_transaction_keeps_previous_selection() {
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ, WRITE], &[]);
    let g = f.register(&c, &PackageOrigin::local());
    g.record_consent(&mut f.db, "work", &[READ]).unwrap();
    f.db.connection().execute_batch("CREATE TEMP TRIGGER fail_write BEFORE INSERT ON profile_grants WHEN NEW.capability='system.audio.write' BEGIN SELECT RAISE(ABORT,'synthetic fault'); END").unwrap();
    assert!(matches!(
        g.record_consent(&mut f.db, "work", &[WRITE]),
        Err(PermissionError::Storage(_))
    ));
    g.check_method(&mut f.db, "work", READ).unwrap();
    assert!(matches!(
        g.check_method(&mut f.db, "work", WRITE),
        Err(PermissionError::Ungranted)
    ));
}

#[test]
fn open_transaction_cannot_serve_a_stale_grant_snapshot() {
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ], &[]);
    let g = f.register(&c, &PackageOrigin::local());
    g.record_consent(&mut f.db, "work", &[READ]).unwrap();
    f.db.connection().execute_batch("BEGIN").unwrap();
    assert!(matches!(
        g.check_method(&mut f.db, "work", READ),
        Err(PermissionError::OpenTransaction)
    ));
    f.db.connection().execute_batch("ROLLBACK").unwrap();
}

#[test]
fn removing_a_profile_or_release_discards_its_grants() {
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ], &[]);
    let g = f.register(&c, &PackageOrigin::local());
    for profile in ["home", "work"] {
        g.record_consent(&mut f.db, profile, &[READ]).unwrap();
    }
    f.db.connection().execute_batch("DELETE FROM profiles WHERE profile_id='work'; INSERT INTO profiles VALUES ('work','Work','',0,0)").unwrap();
    assert!(matches!(
        g.check_method(&mut f.db, "work", READ),
        Err(PermissionError::Ungranted)
    ));
    g.check_method(&mut f.db, "home", READ).unwrap();
    f.db.connection()
        .execute("DELETE FROM packages WHERE digest=?1", [c.sha256_hex()])
        .unwrap();
    let again = f.register(&c, &PackageOrigin::local());
    assert!(matches!(
        again.check_method(&mut f.db, "home", READ),
        Err(PermissionError::Ungranted)
    ));
}

#[test]
fn storage_failure_is_not_consent_or_a_policy_denial() {
    use glint_storage::ErrorCategory;
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ], &[]);
    let g = f.register(&c, &PackageOrigin::local());
    let missing = g.check_method(&mut f.db, "work", READ).unwrap_err();
    assert_eq!(missing.category(), ErrorCategory::PermissionDenied);
    assert_eq!(
        g.check_method(&mut f.db, "work", "system.unknown.read")
            .unwrap_err()
            .category(),
        ErrorCategory::Unsupported
    );
    g.record_consent(&mut f.db, "work", &[READ]).unwrap();
    f.db.connection()
        .execute_batch("DROP TABLE profile_grants")
        .unwrap();
    let error = g.check_method(&mut f.db, "work", READ).unwrap_err();
    assert!(matches!(error, PermissionError::Storage(_)));
    assert_eq!(error.category(), ErrorCategory::Failure);
}

#[test]
fn editing_a_display_copy_preserves_the_readers_verified_package_metadata() {
    let mut f = Fixture::new();
    let c = f.candidate("dev.example.first", "1.0.0", &[READ], &[]);
    let g = f.register(&c, &PackageOrigin::local());
    let metadata = c.verified();
    let mut display = metadata.manifest.clone();
    display.name = "Fixture preview label".into();
    assert_ne!(display.name, metadata.manifest.name);
    assert_eq!(c.sha256_hex(), metadata.sha256_hex());
    assert_eq!(metadata.manifest.required_capabilities, [READ]);
    g.record_consent(&mut f.db, "work", &[READ]).unwrap();
    g.check_method(&mut f.db, "work", READ).unwrap();
}
