//! Waits for D-Bus signals on a thread of its own.

use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{Changed, Watch, join};

use super::{bus_error, failure};
use crate::dbus::{Connection, DbusError};

/// Changes come in bursts; the state is read once they are over.
const BURST: Duration = Duration::from_millis(50);
/// The bus itself went away. It comes back with the session or the system.
const RECONNECT: Duration = Duration::from_secs(5);

/// Everything `service` signals, and whether it runs at all.
pub(super) fn service(
    address: &str,
    service: &str,
    changed: Changed,
) -> Result<Watch, CapabilityError> {
    rules(
        address,
        vec![
            // The bus follows the name to its owner of the moment.
            format!("type='signal',sender='{service}'"),
            owner_rule(&format!("arg0='{service}'")),
        ],
        changed,
    )
}

/// A name with `filter` got, lost or changed its owner.
pub(super) fn owner_rule(filter: &str) -> String {
    format!(
        "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',\
         member='NameOwnerChanged',{filter}"
    )
}

#[derive(Default)]
struct Shared {
    stopped: bool,
    /// Ends the read of the connection that is open now. Without one the
    /// thread looks at `stopped` before it calls anybody.
    closer: Option<UnixStream>,
}

struct BusWatch {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn subscribe(address: &str, rules: &[String]) -> Result<Connection, DbusError> {
    let mut connection = Connection::open(address)?;
    connection.subscribe(rules)?;
    Ok(connection)
}

/// Calls `changed` after each signal that one of `rules` lets through.
pub(super) fn rules(
    address: &str,
    rules: Vec<String>,
    changed: Changed,
) -> Result<Watch, CapabilityError> {
    let to_error = |error: DbusError| bus_error("the message bus", &error);
    let connection = subscribe(address, &rules).map_err(to_error)?;
    let shared = Arc::new((
        Mutex::new(Shared {
            stopped: false,
            closer: Some(connection.closer().map_err(to_error)?),
        }),
        Condvar::new(),
    ));
    let worker = {
        let (shared, address) = (shared.clone(), address.to_owned());
        thread::Builder::new()
            .name("glint-dbus-watch".to_owned())
            .spawn(move || follow(&shared, &address, &rules, connection, &changed))
            .map_err(|error| failure(CapabilityErrorCode::AdapterFailure, error.to_string()))?
    };
    Ok(Box::new(BusWatch {
        shared,
        worker: Some(worker),
    }))
}

fn follow(
    (shared, stop): &(Mutex<Shared>, Condvar),
    address: &str,
    rules: &[String],
    connection: Connection,
    changed: &Changed,
) {
    let mut connection = Some(connection);
    loop {
        if let Some(mut open) = connection.take() {
            while open
                .wait_for_signal()
                .and_then(|()| open.drain_signals(BURST))
                .is_ok()
            {
                if lock(shared).stopped {
                    return;
                }
                changed();
            }
            if lock(shared).stopped {
                return;
            }
            // The bus is gone, and what it told with it.
            changed();
        }
        let mut waiting = lock(shared);
        waiting.closer = None;
        let (waiting, _) = stop
            .wait_timeout_while(waiting, RECONNECT, |shared| !shared.stopped)
            .unwrap_or_else(PoisonError::into_inner);
        if waiting.stopped {
            return;
        }
        drop(waiting);
        let Ok(open) = subscribe(address, rules) else {
            continue;
        };
        let Ok(closer) = open.closer() else {
            continue;
        };
        let mut shared = lock(shared);
        if shared.stopped {
            return;
        }
        shared.closer = Some(closer);
        drop(shared);
        connection = Some(open);
        changed();
    }
}

impl Drop for BusWatch {
    fn drop(&mut self) {
        let mut shared = lock(&self.shared.0);
        shared.stopped = true;
        let closer = shared.closer.take();
        drop(shared);
        self.shared.1.notify_all();
        // A bus that is gone may take seconds to refuse the next connection;
        // nobody has to wait for that.
        if let Some(closer) = closer {
            let _ = closer.shutdown(Shutdown::Both);
            join(&mut self.worker);
        }
    }
}
