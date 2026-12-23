//! `glint registry`, `glint theme browse/search` and `glint theme install`
//! (CLI-005, REG-001, SRC-005) with the real binary: against a server on this
//! computer that stands in for GitHub, and without any network.
//!
//! The server needs a certificate authority that the binary trusts.
//! `SSL_CERT_FILE` names one on Linux only, so what needs an answer from the
//! server runs there; the crates' own tests cover the client on every system.
//! What the commands do offline runs everywhere.
//!
//! Run with `cargo test -p glint-cli --test cli_registry`.

#[path = "../../../crates/glint-sources/tests/support/mod.rs"]
mod remote;
mod support;

use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::thread;

use serde_json::Value;
use support::home::Home;
use support::schema;

const OK: i32 = 0;
const USAGE: i32 = 2;
const NOT_FOUND: i32 = 7;
const DOWNLOAD_FAILED: i32 = 10;

const PROXY_VARIABLES: [&str; 8] = [
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "NO_PROXY",
    "no_proxy",
];

/// `glint ARGS --json` with every request sent to `proxy`.
fn run(
    home: &Home,
    proxy: &str,
    root: &Path,
    args: &[&str],
    expected_exit: i32,
    shape: Option<&str>,
) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_glint"));
    for name in PROXY_VARIABLES {
        command.env_remove(name);
    }
    let output = command
        .args(args)
        .arg("--json")
        .env("GLINT_HOME", home.root())
        .env("HTTPS_PROXY", proxy)
        .env("SSL_CERT_FILE", root)
        .current_dir(home.work())
        .output()
        .expect("run glint");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        output.status.code(),
        Some(expected_exit),
        "glint {args:?}\n{stdout}"
    );
    let envelope: Value = serde_json::from_str(&stdout).expect("one JSON document");
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/glint-cli-output-v1.schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let mut errors = schema::validate(&schema, &envelope);
    if let Some(shape) = shape {
        errors.extend(schema::validate_at(
            &schema,
            &format!("#/$defs/data/{shape}"),
            &envelope["data"],
        ));
    }
    assert!(errors.is_empty(), "glint {args:?}: {errors:#?}\n{stdout}");
    envelope
}

/// Nothing listens there: port 9 is "discard", and reserved.
const NO_NETWORK: &str = "http://127.0.0.1:9";

fn offline(home: &Home, args: &[&str], exit: i32, shape: Option<&str>) -> Value {
    run(home, NO_NETWORK, Path::new("/none.pem"), args, exit, shape)
}

/// REG-002: Glint works with the built-in theme when the library is offline or
/// gone, and says that it is.
#[test]
fn without_a_network_everything_but_discovery_works() {
    let home = Home::new();
    let list = offline(&home, &["registry", "list"], OK, Some("registryList"));
    let registries = list["data"]["registries"].as_array().unwrap();
    assert_eq!(registries.len(), 1);
    assert_eq!(registries[0]["name"], "official");
    assert_eq!(registries[0]["default"], true);
    assert_eq!(
        registries[0]["url"],
        "https://github.com/Astraive/glint-library.git"
    );
    assert_eq!(registries[0]["index"], Value::Null);

    for args in [
        &["registry", "sync"][..],
        &["registry", "sync", "official"],
        &["theme", "browse"],
        &["theme", "search", "mono"],
        &["theme", "install", "official/mono"],
        &["theme", "browse", "--preview", "official/mono"],
        &[
            "registry",
            "add",
            "mine",
            "https://github.com/me/themes.git",
        ],
    ] {
        let envelope = offline(&home, args, DOWNLOAD_FAILED, None);
        assert_eq!(
            envelope["error"]["code"], "GLINT_REGISTRY_OFFLINE",
            "{args:?}"
        );
        assert_eq!(envelope["error"]["details"]["taxonomy"], "download-failed");
        assert!(envelope["error"]["details"]["hint"].is_string());
    }
    let link = "https://downloads.example/midnight.glint";
    let envelope = offline(&home, &["theme", "install", link], DOWNLOAD_FAILED, None);
    assert_eq!(envelope["error"]["code"], "GLINT_SOURCE_OFFLINE");
    assert!(
        !home.root().join("config/config.toml").exists(),
        "a registry that could not be read is not added"
    );

    offline(&home, &["theme", "use", "default"], OK, None);
    let list = offline(&home, &["theme", "list"], OK, None);
    assert_eq!(list["data"]["packages"][0]["id"], "official.default");
    assert_eq!(list["data"]["packages"][0]["active"], true);
}

/// SRC-005: a proxy that Glint cannot use is an error, never a reason to
/// connect without it.
#[test]
fn an_unusable_proxy_is_never_bypassed() {
    let home = Home::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let install = |variables: &[(&str, String)]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_glint"));
        for name in PROXY_VARIABLES {
            command.env_remove(name);
        }
        let output = command
            .args(["theme", "install", "--json"])
            .arg("https://downloads.example/midnight.glint")
            .env("GLINT_HOME", home.root())
            .envs(variables.iter().map(|(name, value)| (*name, value)))
            .current_dir(home.work())
            .output()
            .expect("run glint");
        assert_eq!(output.status.code(), Some(DOWNLOAD_FAILED));
        let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
        envelope["error"]["code"].as_str().unwrap().to_owned()
    };

    let socks = ("ALL_PROXY", format!("socks5://{address}"));
    assert_eq!(
        install(std::slice::from_ref(&socks)),
        "GLINT_SOURCE_PROXY_UNUSABLE"
    );
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "nobody is connected to");

    // The usual pair of variables: the one for https counts.
    listener.set_nonblocking(false).unwrap();
    let proxy = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0; 25];
        stream.read_exact(&mut head).unwrap();
        head
    });
    install(&[socks, ("HTTPS_PROXY", format!("http://{address}"))]);
    assert_eq!(&proxy.join().unwrap(), b"CONNECT downloads.example");
}

#[test]
fn what_cannot_be_meant_is_refused_without_asking_anybody() {
    let home = Home::new();
    for (args, exit, code) in [
        (
            &["registry", "add", "mine", "http://github.com/me/t.git"][..],
            USAGE,
            "GLINT_SOURCE_URL_DISALLOWED_SCHEME",
        ),
        (
            &["registry", "add", "mine", "https://example.org/x.glint"],
            USAGE,
            "GLINT_CLI_USAGE",
        ),
        (
            &["registry", "add", "official", "https://github.com/me/t.git"],
            USAGE,
            "GLINT_REGISTRY_ALREADY_EXISTS",
        ),
        (
            &[
                "registry",
                "add",
                "My Themes",
                "https://github.com/me/t.git",
            ],
            USAGE,
            "GLINT_REGISTRY_INVALID",
        ),
        (
            &["registry", "sync", "friends"],
            NOT_FOUND,
            "GLINT_REGISTRY_UNKNOWN",
        ),
        (
            &["theme", "install", "friends/mono"],
            NOT_FOUND,
            "GLINT_REGISTRY_UNKNOWN",
        ),
        (&["theme", "install", "./x.glint"], USAGE, "GLINT_CLI_USAGE"),
        (
            &[
                "theme",
                "install",
                "--sha256",
                "abc",
                "https://example.org/x.glint",
            ],
            USAGE,
            "GLINT_CLI_USAGE",
        ),
        (
            &["theme", "install", "https://127.0.0.1/x.glint"],
            USAGE,
            "GLINT_SOURCE_URL_IP_LITERAL",
        ),
    ] {
        let envelope = offline(&home, args, exit, None);
        assert_eq!(envelope["error"]["code"], code, "{args:?}");
    }
}

/// What only Linux can run: see the top of this file.
#[cfg(target_os = "linux")]
mod online {
    use std::path::PathBuf;

    use glint_package::pack_directory;
    use serde_json::json;

    use super::remote::{Internet, ROOT, Reply};
    use super::support::daemon::Daemon;
    use super::*;

    const RAW: &str = "raw.githubusercontent.com";
    const HASH_MISMATCH: i32 = 11;
    const UNSUPPORTED: i32 = 3;
    const INVALID_PACKAGE: i32 = 4;

    struct Fixture {
        home: Home,
        internet: Internet,
        root: PathBuf,
    }

    /// A packed theme, and its lowercase hexadecimal SHA-256.
    fn theme(home: &Home, id: &str, version: &str) -> (Vec<u8>, String) {
        let dir = home.work().join(format!("{id}-{version}"));
        fs::create_dir_all(dir.join("dist/panel")).unwrap();
        let manifest = json!({
            "schemaVersion": 1, "kind": "theme", "id": id, "name": id, "version": version,
            "author": { "name": "Fixture" }, "license": "MIT",
            "compatibility": { "glint": "*", "platforms": ["windows", "linux", "macos"] },
            "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
            "optionalCapabilities": ["surface.panel"],
            "surfaces": { "panel": { "entry": "dist/panel/index.html" } }
        });
        fs::write(dir.join("glint.json"), manifest.to_string()).unwrap();
        fs::write(dir.join("dist/panel/index.html"), "<!doctype html><p>x</p>").unwrap();
        let archive = home.work().join(format!("{id}-{version}.glint"));
        let packed = pack_directory(&dir, &archive).unwrap();
        (fs::read(archive).unwrap(), packed.sha256_hex())
    }

    fn entry(id: &str, name: &str, version: &str, path: &str, sha256: &str) -> Value {
        json!({
            "id": id, "kind": "theme", "name": name, "version": version, "path": path,
            "preview": "previews/it.png", "platforms": ["windows", "linux", "macos"],
            "integrity": format!("sha256:{sha256}"),
        })
    }

    fn index(name: &str, packages: &[Value]) -> Reply {
        let index = json!({
            "schemaVersion": 1, "registryId": name, "name": name, "packages": packages,
        });
        Reply::tagged(index.to_string(), name)
    }

    impl Fixture {
        /// The official library with one theme, Mono 1.0.0.
        fn new() -> (Self, String) {
            let home = Home::new();
            let internet = Internet::new();
            let root = home.work().join("root.pem");
            fs::write(&root, ROOT).unwrap();
            let (archive, sha256) = theme(&home, "official.mono", "1.0.0");
            let library = format!("{RAW}/Astraive/glint-library/main");
            let mono = "themes/mono-1.0.0.glint";
            internet.serve(
                &format!("{library}/registry.json"),
                index(
                    "official",
                    &[entry("official.mono", "Mono", "1.0.0", mono, &sha256)],
                ),
            );
            internet.serve(&format!("{library}/{mono}"), Reply::body(archive));
            let fixture = Self {
                home,
                internet,
                root,
            };
            (fixture, sha256)
        }

        fn glint(&self, args: &[&str], exit: i32, shape: Option<&str>) -> Value {
            let proxy = self.internet.proxy();
            run(&self.home, &proxy, &self.root, args, exit, shape)
        }

        fn error(&self, args: &[&str], exit: i32) -> String {
            let envelope = self.glint(args, exit, None);
            envelope["error"]["code"].as_str().unwrap().to_owned()
        }
    }

    #[test]
    fn a_custom_registry_is_listed_beside_the_official_one() {
        let (fixture, _) = Fixture::new();
        let carbon = entry(
            "dev.me.carbon",
            "Carbon",
            "2.0.0",
            "themes/carbon",
            &"0".repeat(64),
        );
        fixture.internet.serve(
            &format!("{RAW}/me/themes/HEAD/registry.json"),
            index("mine", &[carbon]),
        );
        let added = fixture.glint(
            &[
                "registry",
                "add",
                "mine",
                "https://github.com/me/themes.git",
            ],
            OK,
            Some("registryAdd"),
        );
        assert_eq!(added["data"]["index"]["themes"], 1);

        // Each registry keeps its own index.
        let sync = fixture.glint(&["registry", "sync"], OK, Some("registrySync"));
        assert_eq!(
            sync["data"]["registries"],
            json!([
                { "name": "official", "state": "updated", "themes": 1 },
                { "name": "mine", "state": "unchanged", "themes": 1 },
            ])
        );
        let list = fixture.glint(&["registry", "list"], OK, Some("registryList"));
        assert_eq!(list["data"]["registries"][1]["name"], "mine");
        assert_eq!(list["data"]["registries"][1]["default"], false);
        assert_eq!(list["data"]["registries"][1]["index"]["themes"], 1);

        fixture.internet.requests();
        let browse = fixture.glint(&["theme", "browse"], OK, Some("themeBrowse"));
        let ids: Vec<(&str, &str)> = browse["data"]["themes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|theme| {
                (
                    theme["registry"].as_str().unwrap(),
                    theme["id"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            ids,
            [("official", "official.mono"), ("mine", "dev.me.carbon")]
        );
        let search = fixture.glint(&["theme", "search", "carbon"], OK, Some("themeBrowse"));
        assert_eq!(search["data"]["themes"].as_array().unwrap().len(), 1);
        let one = fixture.glint(
            &["theme", "browse", "--registry", "official"],
            OK,
            Some("themeBrowse"),
        );
        assert_eq!(one["data"]["registries"].as_array().unwrap().len(), 1);
        assert!(
            fixture.internet.requests().is_empty(),
            "current indexes are not asked for again, and no preview is loaded"
        );

        // One preview, when it is asked for.
        fixture.internet.serve(
            &format!("{RAW}/me/themes/HEAD/previews/it.png"),
            Reply::body(b"\x89PNG\r\n\x1a\n".as_slice()),
        );
        let preview = fixture.glint(
            &["theme", "browse", "--preview", "mine/carbon"],
            OK,
            Some("themePreview"),
        );
        assert!(Path::new(preview["data"]["path"].as_str().unwrap()).is_file());
        assert_eq!(fixture.internet.requests().len(), 1);
    }

    #[test]
    fn a_theme_is_not_added_as_a_registry_nor_a_registry_installed_as_a_theme() {
        let (fixture, _) = Fixture::new();
        fixture.internet.serve(
            &format!("{RAW}/me/midnight/HEAD/glint.json"),
            Reply::body(fs::read(manifest()).unwrap()),
        );
        let midnight = "https://github.com/me/midnight.git";
        assert_eq!(
            fixture.error(&["registry", "add", "midnight", midnight], USAGE),
            "GLINT_REGISTRY_THEME_SOURCE"
        );
        assert_eq!(
            fixture.error(
                &["registry", "add", "x", "https://github.com/me/nothing.git"],
                NOT_FOUND
            ),
            "GLINT_REGISTRY_NO_INDEX"
        );
        assert!(!fixture.home.root().join("config/config.toml").exists());

        assert_eq!(
            fixture.error(&["theme", "install", midnight], UNSUPPORTED),
            "GLINT_SOURCE_UNSUPPORTED"
        );
        let library = "https://github.com/Astraive/glint-library.git#main";
        assert_eq!(
            fixture.error(&["theme", "install", library], USAGE),
            "GLINT_CLI_USAGE"
        );
    }

    fn manifest() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/package-fixtures/valid-minimal/glint.json")
    }

    /// The same install without and with a core running.
    #[test]
    fn a_listed_theme_and_a_link_are_installed_with_where_they_came_from() {
        for with_core in [false, true] {
            let (fixture, sha256) = Fixture::new();
            let core = with_core.then(|| Daemon::start(&fixture.home.root()));
            let route = if with_core { "daemon" } else { "offline" };

            let installed = fixture.glint(
                &["theme", "install", "official/mono"],
                OK,
                Some("themeImport"),
            );
            let data = &installed["data"];
            assert_eq!(data["route"], route);
            assert_eq!(data["activated"], false);
            let package = &data["package"];
            assert_eq!(package["id"], "official.mono");
            assert_eq!(package["digest"], sha256);
            assert_eq!(
                package["origin"],
                "registry:https://github.com/Astraive/glint-library.git"
            );
            assert_eq!(package["source"]["kind"], "registry");

            let (archive, digest) = theme(&fixture.home, "dev.me.midnight", "1.0.0");
            fixture.internet.serve(
                "downloads.example/midnight.glint?token=hunter2",
                Reply::body(archive),
            );
            let origin = "https://downloads.example/midnight.glint";
            let link = "https://downloads.example/midnight.glint?token=hunter2";
            let installed = fixture.glint(
                &["theme", "install", "--sha256", &digest, link],
                OK,
                Some("themeImport"),
            );
            assert_eq!(
                installed["data"]["package"]["origin"],
                format!("artifact:{origin}")
            );
            let list = fixture.glint(&["theme", "list"], OK, None);
            assert!(!list.to_string().contains("hunter2"), "{list}");
            assert_eq!(installed["data"]["route"], route);

            let before = fixture.home.state();
            let other = "0".repeat(64);
            assert_eq!(
                fixture.error(
                    &["theme", "install", "--sha256", &other, link],
                    HASH_MISMATCH
                ),
                "GLINT_SOURCE_HASH_MISMATCH"
            );
            assert_eq!(fixture.home.state(), before);
            let downloads = fixture.home.root().join("cache/downloads");
            assert_eq!(fs::read_dir(downloads).unwrap().count(), 0);
            drop(core);
        }
    }

    #[test]
    fn a_registry_that_lies_about_a_theme_installs_nothing() {
        let (fixture, sha256) = Fixture::new();
        let library = format!("{RAW}/Astraive/glint-library/main");
        let mono = "themes/mono-1.0.0.glint";
        let before = fixture.home.state();
        for (entry, exit, code) in [
            (
                entry("official.mono", "Mono", "1.0.0", mono, &"0".repeat(64)),
                HASH_MISMATCH,
                "GLINT_SOURCE_HASH_MISMATCH",
            ),
            (
                entry("official.mono", "Mono", "1.1.0", mono, &sha256),
                INVALID_PACKAGE,
                "GLINT_REGISTRY_NOT_AS_LISTED",
            ),
            (
                entry("official.mono", "Mono", "1.0.0", "themes/mono", &sha256),
                UNSUPPORTED,
                "GLINT_SOURCE_UNSUPPORTED",
            ),
        ] {
            let index = json!({
                "schemaVersion": 1, "registryId": "official", "name": "official",
                "packages": [entry],
            });
            fixture.internet.serve(
                &format!("{library}/registry.json"),
                Reply::body(index.to_string()),
            );
            fixture.glint(&["registry", "sync"], OK, Some("registrySync"));
            assert_eq!(
                fixture.error(&["theme", "install", "official/mono"], exit),
                code
            );
            assert_eq!(fixture.home.state(), before);
        }
    }

    /// REG-001: what was synced is still listed when the network is gone, and
    /// what was installed still works.
    #[test]
    fn a_synced_index_and_installed_themes_outlive_the_network() {
        let (mut fixture, _) = Fixture::new();
        fixture.glint(&["theme", "install", "official/mono"], OK, None);
        // Every index is outdated at once.
        let config = fixture.home.root().join("config/config.toml");
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(config, "[registry]\ncache_ttl = \"0s\"\n").unwrap();
        fixture.internet.disconnect();

        let browse = fixture.glint(&["theme", "browse"], OK, Some("themeBrowse"));
        assert_eq!(browse["data"]["registries"][0]["state"], "stale");
        assert_eq!(
            browse["data"]["problems"][0]["code"],
            "GLINT_REGISTRY_OFFLINE"
        );
        assert_eq!(browse["data"]["themes"][0]["id"], "official.mono");

        let sync = fixture.glint(&["registry", "sync"], DOWNLOAD_FAILED, None);
        assert_eq!(sync["error"]["details"]["registries"][0]["state"], "failed");
        fixture.glint(&["theme", "use", "official.mono"], OK, None);
        let list = fixture.glint(&["theme", "list"], OK, None);
        assert_eq!(list["data"]["packages"][0]["active"], true);
    }
}
