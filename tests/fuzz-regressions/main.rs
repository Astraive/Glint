//! Replays committed fuzz input on every CI OS (SEC-007): each minimised
//! crasher under `tests/fuzz-regressions/<target>/` and the seeds the fuzz
//! job starts from. How to add a crasher: `docs/security/fuzzing.md`.

use std::fs;
use std::path::{Path, PathBuf};

use glint_tests::{fuzz_checks, installable_theme, tests_dir};

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

fn replay(target: &str, files: &[PathBuf]) {
    let (_, check) = fuzz_checks::TARGETS
        .into_iter()
        .find(|(name, _)| *name == target)
        .unwrap_or_else(|| panic!("no fuzz target is called {target}"));
    assert!(!files.is_empty(), "nothing to replay for {target}");
    for file in files {
        println!("{target}: {}", file.display());
        check(&fs::read(file).unwrap());
    }
}

#[test]
fn committed_crashers_stay_fixed() {
    let mut targets = 0;
    for entry in fs::read_dir(tests_dir().join("fuzz-regressions")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            replay(path.file_name().unwrap().to_str().unwrap(), &files(&path));
            targets += 1;
        }
    }
    assert!(targets > 0, "the regression corpus is missing");
}

#[test]
fn committed_seeds_hold_the_invariants() {
    let manifests = tests_dir().join("package-fixtures/manifests");
    replay("manifest", &files(&manifests.join("valid")));
    replay("manifest", &files(&manifests.join("invalid")));

    let mut profiles = Vec::new();
    let mut locks = Vec::new();
    for fixture in fs::read_dir(tests_dir().join("profile-fixtures")).unwrap() {
        let fixture = fixture.unwrap().path();
        if fixture.is_dir() {
            for file in files(&fixture) {
                match file.extension().and_then(|extension| extension.to_str()) {
                    Some("json") => profiles.push(file),
                    Some("lock") => locks.push(file),
                    _ => panic!("unexpected fixture {}", file.display()),
                }
            }
        }
    }
    replay("profile", &profiles);
    replay("profile_lock", &locks);
}

#[test]
fn the_archive_check_accepts_a_real_package() {
    let work = tempfile::tempdir().unwrap();
    let archive = work.path().join("theme.glint");
    glint_package::pack_directory(&installable_theme(), &archive).unwrap();
    replay("archive", &[archive]);
}
