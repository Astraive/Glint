//! A theme's way without a network (QA-004): import, export and import again
//! keep every byte, and the installed theme is shown while GitHub cannot be
//! reached.
//!
//! The first test runs everywhere and counts what reaches the only server the
//! program may use. The ignored one runs in CI on Linux in a network namespace
//! that has no way out: it traces every network call of the program and looks at
//! the installed theme in a browser. Run with
//! `cargo test -p glint-cli --test offline_roundtrip`.

mod support;

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;

use glint_installer::{InstalledPackage, Installer};
use glint_storage::GlintPaths;
use serde_json::Value;
use support::home::Home;
use support::pages::check_pages;
use support::project::{Project, files};

fn installed(home: &Home) -> InstalledPackage {
    let mut all = Installer::open(&GlintPaths::under_root(home.root()).unwrap())
        .unwrap()
        .installed()
        .unwrap();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

/// Every file of an installed release with its content.
fn content(package: &InstalledPackage) -> Vec<(String, Vec<u8>)> {
    files(&package.path)
        .into_iter()
        .map(|name| {
            let bytes = fs::read(package.path.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

/// Import, use, export, and import the export on another computer, each
/// through `glint`. Returns the second computer's release.
fn round_trip(glint: impl Fn(&Home, &[&str]) -> Value) -> (InstalledPackage, Home) {
    let creator = Project::new("plain", "declarative");
    let given = creator.path().join("given.glint");
    let packed = creator.theme(&["pack", "-o", given.to_str().unwrap()], None, 0);
    let digest = packed["data"]["sha256"].as_str().unwrap();
    let id = packed["data"]["package"]["id"].as_str().unwrap();

    let first = Home::new();
    let imported = glint(&first, &["theme", "import", given.to_str().unwrap()]);
    assert_eq!(imported["package"]["digest"], digest);
    glint(&first, &["theme", "use", id]);
    let exported = first.work().join("exported.glint");
    let export = glint(
        &first,
        &["theme", "export", "-o", exported.to_str().unwrap(), id],
    );
    assert_eq!(export["archive"]["sha256"], digest);
    assert_eq!(fs::read(&exported).unwrap(), fs::read(&given).unwrap());

    let second = Home::new();
    let again = glint(&second, &["theme", "import", exported.to_str().unwrap()]);
    assert_eq!(again["package"]["digest"], digest);
    glint(&second, &["theme", "use", id]);
    let list = glint(&second, &["theme", "list"]);
    assert_eq!(list["packages"][0]["active"], true);

    let (one, two) = (installed(&first), installed(&second));
    assert_eq!(two.digest, digest);
    let content_two = content(&two);
    assert!(content_two.len() > 1, "the pages and their files");
    assert_eq!(content(&one), content_two, "every asset byte for byte");
    (two, second)
}

fn command(program: &Path, home: &Home, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .env("GLINT_HOME", home.root())
        .current_dir(home.work());
    command
}

fn data(mut command: Command) -> Value {
    let output = command.output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{command:?}\n{text}");
    serde_json::from_str::<Value>(&text).unwrap()["data"].clone()
}

#[test]
fn a_theme_goes_around_without_asking_anybody() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    round_trip(|home, args| {
        let mut command = command(Path::new(env!("CARGO_BIN_EXE_glint")), home, args);
        command.arg("--json").env("HTTPS_PROXY", &proxy);
        command.env_remove("https_proxy").env_remove("NO_PROXY");
        data(command)
    });
    assert!(listener.accept().is_err(), "nobody was connected to");
}

/// `strace` sees every socket a program opens. A core's local socket is no
/// network.
#[test]
#[ignore = "needs strace, a browser and a network namespace without a way out"]
fn an_installed_theme_is_shown_where_there_is_no_network() {
    use std::net::TcpStream;
    for address in ["github.com:443", "1.1.1.1:443"] {
        assert!(TcpStream::connect(address).is_err(), "{address} answers");
    }
    let traces = tempfile::tempdir().unwrap();
    let count = std::cell::Cell::new(0);
    let (package, home) = round_trip(|home, args| {
        let trace = traces.path().join(count.get().to_string());
        count.set(count.get() + 1);
        let glint = env!("CARGO_BIN_EXE_glint");
        let mut traced = vec!["-f", "-qq", "-e", "trace=%network", "-o"];
        traced.push(trace.to_str().unwrap());
        traced.push(glint);
        traced.extend_from_slice(args);
        traced.push("--json");
        let data = data(command(Path::new("strace"), home, &traced));
        let calls = fs::read_to_string(&trace).unwrap();
        assert!(!calls.contains("AF_INET"), "glint {args:?}:\n{calls}");
        data
    });
    assert_eq!(count.get(), 6);
    check_pages(
        &package,
        &[("surfaces/panel.html", &["Plain", "Made with Glint"])],
    );
    drop(home);
}
