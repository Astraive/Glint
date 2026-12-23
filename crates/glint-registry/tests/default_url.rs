//! The bundled official registry is Astraive's `glint-library`, and only a
//! default (REG-005).
//!
//! Run with `cargo test -p glint-registry --test default_url`.

use std::fs;

use glint_registry::{RegistryConfig, Repository};
use glint_storage::GlintPaths;

const OFFICIAL: &str = "https://github.com/Astraive/glint-library.git";

#[test]
fn the_official_registry_is_the_astraive_library() {
    let home = tempfile::tempdir().unwrap();
    let config = RegistryConfig::load(&GlintPaths::under_root(home.path()).unwrap()).unwrap();
    let official = config.get(&config.default).unwrap();
    assert_eq!(official.url, OFFICIAL);
    assert_eq!(official.branch.as_deref(), Some("main"));
    assert_eq!(
        Repository::from(official).index_url().unwrap(),
        "https://raw.githubusercontent.com/Astraive/glint-library/main/registry.json"
    );
}

#[test]
fn the_user_can_point_it_elsewhere_or_use_another_default() {
    let home = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(home.path()).unwrap();
    fs::create_dir_all(paths.config_dir()).unwrap();
    let load = |text: &str| {
        fs::write(paths.config_file(), text).unwrap();
        RegistryConfig::load(&paths).unwrap()
    };

    let config = load("[registries.official]\nurl = \"https://github.com/me/mirror.git\"\n");
    assert_eq!(
        config.get("official").unwrap().url,
        "https://github.com/me/mirror.git"
    );

    let config = load(
        "[registry]\ndefault = \"mine\"\n\
         [registries.mine]\ntype = \"git\"\nurl = \"https://github.com/me/themes.git\"\n",
    );
    assert_eq!(
        config.get(&config.default).unwrap().url,
        "https://github.com/me/themes.git"
    );
}
