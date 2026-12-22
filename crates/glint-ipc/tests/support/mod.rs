//! An in-process server under a temporary data root, and raw frames to it.

use std::sync::Arc;
use std::time::Duration;

use glint_ipc::codec::{
    MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, decode_server_frame, encode_frame, read_frame,
    write_frame,
};
use glint_ipc::{
    ClientFrame, Control, CoreSnapshot, Endpoint, Hello, Hub, IpcError, Outcome, RawConnection,
    SUPPORTED_VERSIONS, ServerFrame, ServerHandle, ServerOptions, serve,
};
use glint_storage::GlintPaths;

/// Takes this long to answer a shutdown request.
struct Host(Duration);

impl Control for Host {
    fn shutdown(&self) -> Result<bool, IpcError> {
        std::thread::sleep(self.0);
        Ok(true)
    }
}

pub struct Fixture {
    pub paths: GlintPaths,
    pub hub: Arc<Hub>,
    server: Option<ServerHandle>,
}

impl Fixture {
    pub fn new(paths: GlintPaths, options: ServerOptions, host_delay: Duration) -> Self {
        paths.ensure_dirs().unwrap();
        let hub = Arc::new(Hub::new(CoreSnapshot::new(std::process::id())));
        let server = serve(
            &paths,
            Arc::clone(&hub),
            Arc::new(Host(host_delay)),
            options,
        )
        .unwrap();
        Self {
            paths,
            hub,
            server: Some(server),
        }
    }

    pub fn endpoint(&self) -> Endpoint {
        self.server.as_ref().unwrap().endpoint().clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.hub.close("test over");
        if let Some(server) = self.server.take() {
            server.stop();
        }
    }
}

pub fn send(raw: &mut RawConnection, frame: &ClientFrame) {
    write_frame(raw, &encode_frame(frame, MAX_REQUEST_BYTES).unwrap()).unwrap();
}

pub fn send_hello(raw: &mut RawConnection) {
    let hello = Hello::new(SUPPORTED_VERSIONS, "raw-test");
    send(raw, &ClientFrame::Hello(hello));
}

/// Read the error about the connection itself that the server parts with.
pub fn parting_error(raw: &mut RawConnection) -> IpcError {
    let body = read_frame(raw, MAX_RESPONSE_BYTES).unwrap().unwrap();
    let error = match decode_server_frame(&body).unwrap() {
        ServerFrame::Response(response) if response.request_id.is_none() => match response.result {
            Outcome::Error(error) => error,
            Outcome::Ok(body) => panic!("expected an error, got {body:?}"),
        },
        other => panic!("expected an error about the connection, got {other:?}"),
    };
    // Then it closes, which may surface as an error.
    assert!(matches!(
        read_frame(raw, MAX_RESPONSE_BYTES),
        Ok(None) | Err(_)
    ));
    error
}
