//! An in-process server under a temporary data root.

use std::sync::Arc;
use std::time::Duration;

use glint_ipc::{
    Control, CoreSnapshot, Endpoint, Hub, IpcError, ServerHandle, ServerOptions, serve,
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
