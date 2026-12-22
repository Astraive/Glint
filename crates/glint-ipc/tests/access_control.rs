//! SEC-002: only the user running the core can use its endpoint, and a
//! client uses only an endpoint of its own user. The tests that need a
//! second OS account are ignored by default; CI runs them on every OS with
//! `--ignored` (see `.github/workflows/repository-checks.yml`).

#[cfg(windows)]
#[path = "support/impersonate.rs"]
mod impersonate;
#[cfg(unix)]
#[path = "support/raw.rs"]
mod raw;
mod support;

use std::time::Duration;

use glint_ipc::{Client, ServerOptions};
use glint_storage::GlintPaths;
use support::Fixture;

fn fixture(root: &std::path::Path) -> Fixture {
    let paths = GlintPaths::under_root(root).unwrap();
    let options = ServerOptions::named("glint-test/0");
    Fixture::new(paths, options, Duration::ZERO)
}

fn refused_users(fixture: &Fixture) -> u64 {
    let mut client = Client::connect(&fixture.paths).unwrap();
    client.status().unwrap().connections.unwrap().refused_user
}

#[test]
fn the_same_user_is_served() {
    let root = tempfile::tempdir().unwrap();
    let fixture = fixture(root.path());
    assert_eq!(refused_users(&fixture), 0);
}

/// On Unix the other user is a process started with `sudo`: `nobody`, whom
/// the file permissions stop, and root, whom only the server's own check
/// does.
#[cfg(unix)]
mod unix {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::path::Path;
    use std::process::{Command, Stdio};

    use glint_ipc::{Client, ClientOptions, Endpoint, ErrorCode, RawConnection};
    use glint_storage::GlintPaths;

    use super::raw::{parting_error, send_hello};
    use super::{fixture, refused_users};

    /// The data root for the two helpers below.
    const ROOT_ENV: &str = "GLINT_IPC_TEST_ROOT";

    /// A directory and a copy of this test program every user can reach.
    fn shared_dir() -> tempfile::TempDir {
        let dir = tempfile::Builder::new()
            .prefix("glint-ipc")
            .tempdir_in("/tmp")
            .unwrap();
        let everyone = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(dir.path(), everyone.clone()).unwrap();
        let program = dir.path().join("test-program");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        std::fs::set_permissions(&program, everyone).unwrap();
        dir
    }

    /// The helper test `name`, run as `user`.
    fn helper(dir: &Path, user: &str, name: &str) -> Command {
        let mut command = Command::new("sudo");
        command
            .args(["-n", "-u", user, "--", "env"])
            .arg(format!("{ROOT_ENV}={}", dir.join("home").display()))
            .arg(dir.join("test-program"))
            .args(["--exact", name, "--nocapture"])
            .current_dir("/");
        command
    }

    fn uid_of(user: &str) -> String {
        let output = Command::new("id").args(["-u", user]).output().unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn socket() -> Option<Endpoint> {
        let root = std::env::var_os(ROOT_ENV)?;
        Some(Endpoint::generate(&GlintPaths::under_root(root).unwrap()))
    }

    #[test]
    #[ignore = "needs sudo to act as another user"]
    fn another_user_is_refused() {
        let dir = shared_dir();
        let fixture = fixture(&dir.path().join("home"));
        // The helper cannot read the endpoint record, but knows the path.
        assert_eq!(Endpoint::generate(&fixture.paths), fixture.endpoint());
        // How far each gets, and what it is told there.
        for (user, expected) in [
            ("nobody", "connect: GLINT_IPC_PERMISSION_DENIED"),
            ("root", "answer: GLINT_IPC_PERMISSION_DENIED"),
        ] {
            let child = helper(dir.path(), user, "unix::connect_as_this_user")
                .output()
                .unwrap();
            let output = String::from_utf8_lossy(&child.stdout);
            println!("{user}: {output}");
            assert!(child.status.success(), "{user}: {output}");
            let uid = format!("uid: {}\n", uid_of(user));
            assert!(output.contains(&uid), "{user}: {output}");
            assert!(output.contains(expected), "{user}: {output}");
        }
        assert_eq!(refused_users(&fixture), 1);
    }

    /// Runs as the other user of `another_user_is_refused`; does nothing
    /// when run on its own.
    #[test]
    fn connect_as_this_user() {
        let Some(endpoint) = socket() else { return };
        println!("uid: {}", nix::unistd::geteuid());
        match RawConnection::connect(&endpoint) {
            Err(error) => println!("connect: {}", error.code()),
            Ok(mut raw) => {
                send_hello(&mut raw);
                println!("answer: {}", parting_error(&mut raw).code());
            }
        }
    }

    #[test]
    #[ignore = "needs sudo to act as another user"]
    fn another_users_server_is_refused() {
        let dir = shared_dir();
        let paths = GlintPaths::under_root(dir.path().join("home")).unwrap();
        paths.ensure_dirs().unwrap();
        let mut child = helper(dir.path(), "root", "unix::serve_as_this_user")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("listening") {
            line.clear();
            assert_ne!(output.read_line(&mut line).unwrap(), 0, "no server");
        }
        let endpoint = Endpoint::generate(&paths);
        let error = Client::connect_with(&endpoint, ClientOptions::default()).unwrap_err();
        assert_eq!(error.code(), ErrorCode::PermissionDenied);
        // The connection was made, and nothing was sent over it.
        let mut rest = String::new();
        output.read_to_string(&mut rest).unwrap();
        assert!(rest.contains("received: 0 bytes"), "{rest}");
        assert!(child.wait().unwrap().success());
    }

    /// Runs as the other user of `another_users_server_is_refused`; does
    /// nothing when run on its own.
    #[test]
    fn serve_as_this_user() {
        let Some(endpoint) = socket() else { return };
        let listener = UnixListener::bind(endpoint.name()).unwrap();
        let everyone = std::fs::Permissions::from_mode(0o666);
        std::fs::set_permissions(endpoint.name(), everyone).unwrap();
        println!("listening");
        std::io::stdout().flush().unwrap();
        let (mut client, _) = listener.accept().unwrap();
        let mut received = Vec::new();
        client.read_to_end(&mut received).unwrap();
        println!("received: {} bytes", received.len());
    }
}

/// On Windows the test thread takes on the other identity while it
/// connects.
#[cfg(windows)]
mod windows {
    use glint_ipc::{Client, ClientOptions, Endpoint, ErrorCode, RawConnection};
    use glint_storage::GlintPaths;
    use interprocess::local_socket::prelude::*;
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions};
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;

    use super::{fixture, refused_users};
    use crate::impersonate::{Identity, OPEN_TO_ALL};

    /// A pipe at `endpoint` that anybody may open.
    fn open_listener(endpoint: &Endpoint) -> LocalSocketListener {
        let sddl = widestring::U16CString::from_str(OPEN_TO_ALL).unwrap();
        ListenerOptions::new()
            .name(endpoint.name().to_ns_name::<GenericNamespaced>().unwrap())
            .security_descriptor(SecurityDescriptor::deserialize(&sddl).unwrap())
            .create_sync()
            .unwrap()
    }

    fn refused_as(identity: &Identity) {
        let root = tempfile::tempdir().unwrap();
        let fixture = fixture(root.path());
        let endpoint = fixture.endpoint();
        let error = identity
            .run(|| RawConnection::connect(&endpoint))
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::PermissionDenied);
        // Windows refused it, so the server never saw it.
        assert_eq!(refused_users(&fixture), 0);

        // The endpoint is why: the same identity can open a pipe that lets
        // it.
        let endpoint = Endpoint::generate(&fixture.paths);
        let _listener = open_listener(&endpoint);
        identity.run(|| RawConnection::connect(&endpoint)).unwrap();
    }

    #[test]
    fn a_sandboxed_process_of_the_same_user_is_refused() {
        refused_as(&Identity::sandboxed());
    }

    #[test]
    #[ignore = "needs a second account in GLINT_TEST_OTHER_USER and GLINT_TEST_OTHER_PASSWORD"]
    fn another_user_is_refused() {
        refused_as(&Identity::other_user());
    }

    #[test]
    #[ignore = "needs a second account in GLINT_TEST_OTHER_USER and GLINT_TEST_OTHER_PASSWORD"]
    fn another_users_server_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(root.path()).unwrap();
        let endpoint = Endpoint::generate(&paths);
        let _listener = Identity::other_user().run(|| open_listener(&endpoint));
        let error = Client::connect_with(&endpoint, ClientOptions::default()).unwrap_err();
        assert_eq!(error.code(), ErrorCode::PermissionDenied);
    }
}
