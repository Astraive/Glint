//! The configured registries (REG-002): the bundled official one, the user's
//! own, and adding one without touching the rest of `config.toml`.
//!
//! Run with `cargo test -p glint-registry --test config`.

use std::fs;

use glint_registry::{RegistryConfig, RegistryEdit, RegistryErrorCode as C, Repository};
use glint_storage::GlintPaths;

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn paths(&self) -> GlintPaths {
        GlintPaths::under_root(self.dir.path()).unwrap()
    }

    fn write(&self, text: &str) {
        let file = self.paths().config_file();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn text(&self) -> String {
        fs::read_to_string(self.paths().config_file()).unwrap()
    }
}

fn repository(url: &str, reference: Option<&str>, subpath: Option<&str>) -> Repository {
    Repository {
        url: url.to_owned(),
        reference: reference.map(str::to_owned),
        subpath: subpath.map(str::to_owned),
    }
}

#[test]
fn the_default_registry_needs_no_config_file() {
    let home = Home::new();
    let config = RegistryConfig::load(&home.paths()).unwrap();
    assert_eq!(config.default, "official");
    assert_eq!(config.entries.keys().collect::<Vec<_>>(), ["official"]);
    assert!(config.get(&config.default).is_ok());
    assert_eq!(
        config.get("friends").unwrap_err().code(),
        C::UnknownRegistry
    );
    assert!(
        !home.paths().config_file().exists(),
        "loading writes nothing"
    );
}

#[test]
fn an_added_registry_stands_beside_the_official_one() {
    let home = Home::new();
    let friends = repository(
        "https://github.com/me/themes.git",
        Some("v2"),
        Some("catalog/desktop"),
    );
    let edit = RegistryEdit::add(&home.paths(), "friends", &friends).unwrap();
    assert!(!home.paths().config_file().exists(), "not before `save`");
    edit.save().unwrap();

    let config = RegistryConfig::load(&home.paths()).unwrap();
    assert_eq!(
        config.entries.keys().collect::<Vec<_>>(),
        ["friends", "official"]
    );
    assert_eq!(config.default, "official");
    assert_eq!(Repository::from(config.get("friends").unwrap()), friends);
    assert_eq!(
        config.get("friends").unwrap().origin().as_str(),
        "registry:https://github.com/me/themes.git"
    );

    // A second one, and what the user wrote stays word for word.
    let written = "# mine\n[theme]\nauto_update = false # on purpose\n\n\
                   [registries.official]\nbranch = \"stable\"";
    home.write(written);
    let plain = repository("https://gitlab.com/team/themes.git", None, None);
    RegistryEdit::add(&home.paths(), "team", &plain)
        .unwrap()
        .save()
        .unwrap();
    assert_eq!(
        home.text(),
        format!(
            "{written}\n\n[registries.team]\ntype = \"git\"\n\
             url = \"https://gitlab.com/team/themes.git\"\n"
        )
    );
    let config = RegistryConfig::load(&home.paths()).unwrap();
    assert_eq!(
        config.get("official").unwrap().branch.as_deref(),
        Some("stable")
    );
    assert_eq!(config.get("team").unwrap().branch, None);
}

#[test]
fn a_registry_that_cannot_be_added_changes_nothing() {
    let home = Home::new();
    let text = "[registries.friends]\ntype = \"git\"\nurl = \"https://github.com/me/a.git\"\n";
    home.write(text);
    let good = repository("https://github.com/me/themes.git", None, None);
    for (name, repository, code) in [
        ("friends", &good, C::AlreadyExists),
        ("official", &good, C::AlreadyExists),
        ("Friends 2", &good, C::InvalidRegistry),
        ("a.b", &good, C::InvalidRegistry),
        ("\"quoted\"", &good, C::InvalidRegistry),
        (
            "x]\n[security]\nconfirm_new_permissions = false\n[registries.y",
            &good,
            C::InvalidRegistry,
        ),
        (
            "insecure",
            &repository("http://github.com/me/themes.git", None, None),
            C::InvalidRegistry,
        ),
        (
            "outside",
            &repository("https://github.com/me/themes.git", None, Some("../x")),
            C::InvalidRegistry,
        ),
    ] {
        let error = RegistryEdit::add(&home.paths(), name, repository).unwrap_err();
        assert_eq!(error.code(), code, "{name}: {error}");
        assert_eq!(home.text(), text);
    }

    home.write("[registries.friends\n");
    assert_eq!(
        RegistryConfig::load(&home.paths()).unwrap_err().code(),
        C::InvalidConfig,
        "a mistake is said, not skipped"
    );
}
