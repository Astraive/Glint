//! What `glint doctor` and `glint status` find out (CLI-003), also shown by
//! the manager (MGR-009, MGR-011).

use std::fmt;
use std::fs;
use std::path::Path;
use std::time::Duration;

use glint_core::{InstanceProbe, probe_instance};
use glint_ipc::{
    CapabilitySummary, Client, ClientOptions, ConnectionCounts, Endpoint, SUPPORTED_VERSIONS,
    SnapshotReply, SurfaceResolution, Transport,
};
use glint_platform::{CapabilityError, registry};
use glint_renderer::Engine;
use glint_storage::rusqlite::{Connection, OpenFlags, OptionalExtension};
use glint_storage::{ActiveTheme, GlintPaths};
use serde_json::{Value, json};

use crate::OUTPUT_SCHEMA_VERSION;
use crate::redact::{
    Redactor, desktop_hint, known_discovery_code, known_lifecycle, known_origin,
    known_provider_state,
};

/// A look at the session's Wayland registry: each advertised interface with
/// its version, or why it could not be read.
pub type WaylandRegistry = Result<Vec<(String, u32)>, CapabilityError>;

/// The engine of the system that shows theme pages.
#[derive(Debug, Clone)]
pub struct WebView {
    /// Which one.
    pub engine: Engine,
    /// The installed version, or why there is none and how to get it.
    pub version: Result<String, String>,
}

/// The protocols a Wayland desktop shell needs, and what for. Only these are
/// reported by name.
const WAYLAND_PROTOCOLS: &[(&str, &str)] = &[
    ("zwlr_layer_shell_v1", "panels, docks and overlays"),
    ("xdg_wm_base", "ordinary windows"),
    ("wp_fractional_scale_manager_v1", "sharp fractional scaling"),
    ("wp_viewporter", "scaling and cropping"),
    ("ext_workspace_manager_v1", "workspaces"),
    ("ext_foreign_toplevel_list_v1", "a list of windows"),
    (
        "zwlr_foreign_toplevel_manager_v1",
        "switching between windows",
    ),
    ("ext_idle_notifier_v1", "idle times"),
    ("ext_session_lock_manager_v1", "a lock screen"),
];

pub(crate) fn known_wayland_interface(name: &str) -> bool {
    WAYLAND_PROTOCOLS.iter().any(|(known, _)| *known == name)
}

/// What a look at Glint found, not redacted yet.
#[derive(Debug)]
pub struct Findings {
    /// The machine-readable report.
    pub data: Value,
    text: String,
    sensitive: bool,
    redactor: Redactor,
}

impl Findings {
    /// The report and its text for people. The user name, home and Glint
    /// paths and the computer name are replaced, unless the caller asked for
    /// sensitive values.
    pub fn finish(self) -> (Value, String) {
        if self.sensitive {
            (self.data, self.text)
        } else {
            (
                self.redactor.value(self.data),
                self.redactor.text(&self.text),
            )
        }
    }

    /// Replaces the values that identify the user.
    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }
}

/// `{profile, digest, revision}` or `null`.
fn active_json(active: Option<&ActiveTheme>) -> Value {
    active.map_or(Value::Null, |active| {
        json!({
            "profile": active.profile_id,
            "digest": active.package_digest,
            "revision": active.revision,
        })
    })
}

/// What diagnostics never collect, so they cannot leak it.
const NOT_COLLECTED: &[&str] = &[
    "wifi-ssids",
    "window-titles",
    "access-tokens",
    "environment-variables",
    "package-contents",
];

/// Where the core stands, as seen from another process.
struct CoreProbe {
    /// `running`, `not-running` or `unreachable`.
    state: &'static str,
    /// The instance lock owner's pid, when recorded.
    pid: Option<u32>,
    snapshot: Option<SnapshotReply>,
    server: Option<(String, u32)>,
    /// Connections the core turned away or gave up on (COR-009).
    connections: Option<ConnectionCounts>,
    /// A stale endpoint record was found (a core that crashed).
    stale_record: bool,
    error: Option<(String, String)>,
}

fn probe_core(paths: &GlintPaths, client: ClientOptions) -> CoreProbe {
    let (running, pid) = match probe_instance(paths) {
        Ok(InstanceProbe::Running(owner)) => (true, owner.map(|o| o.pid)),
        _ => (false, None),
    };
    let mut probe = CoreProbe {
        state: if running {
            "unreachable"
        } else {
            "not-running"
        },
        pid,
        snapshot: None,
        server: None,
        connections: None,
        stale_record: false,
        error: None,
    };
    let endpoint = match Endpoint::read(paths) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            if running {
                probe.error = Some((error.code().as_str().to_owned(), error.message().to_owned()));
            }
            return probe;
        }
    };
    let mut client = match Client::connect_with(&endpoint, client) {
        Ok(client) => client,
        Err(error) => {
            if running {
                probe.error = Some((error.code().as_str().to_owned(), error.message().to_owned()));
            } else {
                probe.stale_record = true;
            }
            return probe;
        }
    };
    probe.server = Some((client.welcome().server.clone(), client.api_version()));
    match client.snapshot() {
        Ok(snapshot) => {
            probe.state = "running";
            probe.pid = Some(snapshot.snapshot.pid);
            probe.snapshot = Some(snapshot);
            probe.connections = client.status().ok().and_then(|status| status.connections);
        }
        Err(error) => {
            probe.state = "unreachable";
            probe.error = Some((error.code().as_str().to_owned(), error.message().to_owned()));
        }
    }
    probe
}

/// What `doctor` adds about connections the core did not serve, if any.
fn turned_away(connections: Option<ConnectionCounts>) -> String {
    let Some(counts) = connections else {
        return String::new();
    };
    let refused = counts.refused_busy + counts.refused_client_limit + counts.refused_user;
    if refused + counts.timed_out == 0 {
        return String::new();
    }
    format!(
        "; since it started {refused} IPC connections were refused and {} timed out",
        counts.timed_out
    )
}

fn core_json(probe: &CoreProbe) -> Value {
    let snapshot = probe.snapshot.as_ref();
    json!({
        "state": probe.state,
        "pid": probe.pid,
        "lifecycle": snapshot.map(|s| s.snapshot.lifecycle.clone()),
        "daemon": snapshot.map(|s| s.snapshot.daemon.clone()),
        "sequence": snapshot.map(|s| s.sequence),
        "server": probe.server.as_ref().map(|(name, _)| name.clone()),
        "apiVersion": probe.server.as_ref().map(|(_, version)| *version),
        "connections": probe.connections.map(|counts| json!({
            "refusedBusy": counts.refused_busy,
            "refusedClientLimit": counts.refused_client_limit,
            "refusedUser": counts.refused_user,
            "timedOut": counts.timed_out,
        })),
        "staleEndpointRecord": probe.stale_record,
        "error": probe.error.as_ref().map(|(code, message)| json!({
            "code": code,
            "message": message,
        })),
    })
}

fn presented_json(probe: &CoreProbe) -> Value {
    probe
        .snapshot
        .as_ref()
        .and_then(|s| s.snapshot.theme.as_ref())
        .map_or(Value::Null, |theme| {
            json!({
                "themeId": theme.theme_id,
                "version": theme.version,
                "origin": theme.origin,
                "profile": theme.profile_id,
                "digest": theme.digest,
                "fallbackReason": theme.fallback_reason,
                "surfaces": theme.surfaces,
                "skippedSurfaces": theme.skipped,
                "resolution": theme.resolution,
            })
        })
}

/// One line per surface: the documented resolution fields (PRF-003).
fn resolution_text(resolution: &[SurfaceResolution]) -> String {
    let or_none = |value: &Option<String>| value.clone().unwrap_or_else(|| "none".to_owned());
    resolution
        .iter()
        .map(|surface| {
            let permissions: Vec<String> = surface
                .permissions
                .iter()
                .map(|permission| {
                    let state = if permission.granted {
                        ""
                    } else {
                        " (not granted)"
                    };
                    format!("{}{state}", permission.id)
                })
                .collect();
            format!(
                "  {}: source {}; override {}; host {}; capability {}; permissions {}; fallback {}\n",
                surface.surface,
                or_none(&surface.source),
                or_none(&surface.override_theme),
                surface.host,
                surface.capability,
                if permissions.is_empty() {
                    "none".to_owned()
                } else {
                    permissions.join(", ")
                },
                surface.fallback.as_ref().map_or_else(
                    || "none".to_owned(),
                    |fallback| format!(
                        "{} ({}: {})",
                        fallback.to.as_deref().unwrap_or("not shown"),
                        fallback.from,
                        fallback.reason
                    )
                ),
            )
        })
        .collect()
}

/// What a read-only look at the state database found.
#[derive(Default)]
struct DbInspection {
    present: bool,
    readable: bool,
    schema_version: Option<u32>,
    quick_check: Option<String>,
    packages: Option<u64>,
    profiles: Option<u64>,
    pins: Option<u64>,
    active_profile_locks: ActiveProfileLocks,
    pending_installs: Option<u64>,
    pending_applies: Option<u64>,
    /// SQLite cannot open the path at all; `error` says why.
    path_too_long: bool,
    error: Option<String>,
}

fn count_rows(conn: &Connection, table: &str) -> Option<u64> {
    let exists: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .ok()?;
    if !exists {
        return None;
    }
    // `table` is one of the fixed names below, never user input.
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get::<_, i64>(0)
    })
    .ok()
    .and_then(|n| u64::try_from(n).ok())
}

#[derive(Default)]
enum ActiveProfileLocks {
    #[default]
    Unavailable,
    NoActiveProfile,
    Count(u64),
}

fn inspect_active_profile_locks(conn: &Connection) -> ActiveProfileLocks {
    // Select only numbers, and read the active profile and its locks in one
    // query. An active profile without locks still produces a zero count.
    match conn
        .query_row(
            "SELECT COUNT(l.digest)
             FROM active_profile AS a
             LEFT JOIN install_locks AS l ON l.profile_id = a.profile_id
             WHERE a.singleton = 1
             GROUP BY a.profile_id",
            [],
            |row| row.get::<_, i64>(0),
        )
        .optional()
    {
        Ok(Some(count)) => {
            u64::try_from(count).map_or(ActiveProfileLocks::Unavailable, ActiveProfileLocks::Count)
        }
        Ok(None) => ActiveProfileLocks::NoActiveProfile,
        Err(_) => ActiveProfileLocks::Unavailable,
    }
}

fn inspect_database(paths: &GlintPaths, include_active_profile_locks: bool) -> DbInspection {
    let path = match paths.sqlite_file() {
        Ok(path) => path,
        Err(error) => {
            return DbInspection {
                present: paths.database_file().is_file(),
                path_too_long: true,
                error: Some(error.to_string()),
                ..DbInspection::default()
            };
        }
    };
    let mut found = DbInspection {
        present: path.is_file(),
        ..DbInspection::default()
    };
    if !found.present {
        return found;
    }
    let conn = match Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(conn) => conn,
        Err(error) => {
            found.error = Some(error.to_string());
            return found;
        }
    };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    match conn
        .query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))
        .optional()
    {
        Ok(check) => {
            found.readable = true;
            found.quick_check = check;
        }
        Err(error) => {
            found.error = Some(error.to_string());
            return found;
        }
    }
    found.schema_version = conn
        .query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
        .ok();
    found.packages = count_rows(&conn, "packages");
    found.profiles = count_rows(&conn, "profiles");
    found.pins = count_rows(&conn, "install_locks");
    if include_active_profile_locks
        && found.quick_check.as_deref() == Some("ok")
        && found
            .schema_version
            .is_some_and(|v| (1..=glint_storage::latest_schema_version()).contains(&v))
    {
        found.active_profile_locks = inspect_active_profile_locks(&conn);
    }
    found.pending_installs = count_rows(&conn, "install_journal");
    found.pending_applies = count_rows(&conn, "apply_journal");
    found
}

fn entries(dir: &Path) -> Option<u64> {
    fs::read_dir(dir)
        .ok()
        .map(|entries| u64::try_from(entries.count()).unwrap_or(u64::MAX))
}

fn dir_json(path: &Path) -> Value {
    json!({
        "path": path.display().to_string(),
        "exists": path.exists(),
        "directory": glint_storage::is_real_dir(path),
    })
}

fn system_json() -> Value {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    // Session and desktop hints only; values are reduced to a fixed
    // vocabulary, never echoed raw, and never prove protocol support.
    let session = if cfg!(windows) {
        match env("SESSIONNAME") {
            Some(name) if name.eq_ignore_ascii_case("console") => "console",
            Some(name) if name.to_ascii_uppercase().starts_with("RDP") => "remote-desktop",
            Some(_) => "other",
            None => "unknown",
        }
    } else {
        match env("XDG_SESSION_TYPE").as_deref() {
            Some("wayland") => "wayland",
            Some("x11") => "x11",
            Some("tty") => "tty",
            Some(_) => "other",
            None if cfg!(target_os = "macos") => "aqua",
            None => "unknown",
        }
    };
    let compositor = if cfg!(windows) {
        Some("dwm")
    } else if cfg!(target_os = "macos") {
        Some("quartz")
    } else {
        env("XDG_CURRENT_DESKTOP").as_deref().and_then(desktop_hint)
    };
    json!({
        "os": std::env::consts::OS,
        "family": std::env::consts::FAMILY,
        "arch": std::env::consts::ARCH,
        "session": session,
        "compositor": compositor,
        "wayland": if cfg!(any(windows, target_os = "macos")) {
            "not-applicable"
        } else if env("WAYLAND_DISPLAY").is_some() {
            "detected"
        } else {
            "not-detected"
        },
    })
}

fn versions_json(probe: &CoreProbe) -> Value {
    json!({
        "glint": env!("CARGO_PKG_VERSION"),
        "cliOutputSchema": OUTPUT_SCHEMA_VERSION,
        "ipcApi": { "min": SUPPORTED_VERSIONS.min, "max": SUPPORTED_VERSIONS.max },
        "core": probe.server.as_ref().map(|(name, _)| name.clone()),
        "databaseSchema": glint_storage::latest_schema_version(),
        "manifestSchema": glint_schema::SUPPORTED_SCHEMA_VERSION,
        "entrypoint": glint_schema::SUPPORTED_ENTRYPOINT_VERSION,
    })
}

struct Check {
    id: &'static str,
    status: &'static str,
    message: String,
}

fn check(id: &'static str, status: &'static str, message: impl Into<String>) -> Check {
    Check {
        id,
        status,
        message: message.into(),
    }
}

fn rank(status: &str) -> u8 {
    match status {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    }
}

fn privacy_json(sensitive: bool, redactor: &Redactor) -> Value {
    json!({
        "redacted": !sensitive,
        "notCollected": NOT_COLLECTED,
        "notRedacted": redactor.skipped(),
    })
}

/// `glint doctor`: checks, system, versions, paths, storage, core and theme.
/// Reads only: the core is asked with read requests, the database is opened
/// read-only and only when it exists. `paths` may have failed to resolve;
/// that is a finding too. `client` says how long to wait for the core.
/// `wayland` is what the caller's adapter saw of the session's registry,
/// `None` when it did not look. `webview` is the system's engine for theme pages,
/// `None` where Glint has no surface host yet.
pub fn doctor(
    paths: Result<&GlintPaths, impl fmt::Display>,
    client: ClientOptions,
    wayland: Option<&WaylandRegistry>,
    webview: Option<&WebView>,
    sensitive: bool,
) -> Findings {
    let redactor = Redactor::for_user(paths.as_ref().ok().copied());
    let mut checks = Vec::new();

    let paths = match paths {
        Ok(paths) => paths,
        Err(error) => {
            checks.push(check(
                "paths",
                "fail",
                format!("Glint's directories cannot be resolved: {error}"),
            ));
            let data = json!({
                "redacted": !sensitive,
                "overall": "fail",
                "checks": checks_json(&checks),
                "system": system_json(),
                "versions": versions_json(&CoreProbe {
                    state: "not-running",
                    pid: None,
                    snapshot: None,
                    server: None,
                    connections: None,
                    stale_record: false,
                    error: None,
                }),
                "paths": Value::Null,
                "storage": Value::Null,
                "installer": Value::Null,
                "core": Value::Null,
                "capabilities": Value::Null,
                "renderer": renderer_json(webview),
                "protocols": protocols_json(wayland),
                "theme": Value::Null,
                "warnings": [],
                "privacy": privacy_json(sensitive, &redactor),
            });
            return Findings {
                data,
                text: "doctor: Glint's directories cannot be resolved".to_owned(),
                sensitive,
                redactor,
            };
        }
    };

    // Paths.
    let data_exists = glint_storage::is_real_dir(paths.data_dir());
    checks.push(if data_exists {
        check("paths", "ok", "Glint's directories exist")
    } else {
        check(
            "paths",
            "warn",
            "the data directory does not exist yet; the first state command or core start creates it",
        )
    });

    // Storage (read-only).
    let db = inspect_database(paths, true);
    let latest = glint_storage::latest_schema_version();
    let mut database_check = match (&db.error, db.present, db.schema_version) {
        (Some(error), _, _) if db.path_too_long => check("database", "fail", error.clone()),
        (Some(error), _, _) => check(
            "database",
            "fail",
            format!(
                "the state database cannot be read: {error}; the next start quarantines and recreates it"
            ),
        ),
        (None, false, _) => check(
            "database",
            "ok",
            "no state database yet (nothing installed)",
        ),
        (None, true, _) if db.quick_check.as_deref() != Some("ok") => check(
            "database",
            "fail",
            format!(
                "quick_check reported {}; the next start quarantines and recreates it",
                db.quick_check.as_deref().unwrap_or("nothing")
            ),
        ),
        (None, true, Some(version)) if version > latest => check(
            "database",
            "fail",
            format!(
                "schema {version} is newer than this build's {latest}, so only the newer Glint can use it; \
                 `glint safe-mode` keeps it aside and starts a fresh one"
            ),
        ),
        (None, true, Some(version)) if version < latest => check(
            "database",
            "warn",
            format!("schema {version}; migrations to {latest} run at the next start"),
        ),
        _ => check("database", "ok", format!("schema {latest}, quick_check ok")),
    };
    database_check
        .message
        .push_str("; active profile install locks: ");
    match db.active_profile_locks {
        ActiveProfileLocks::Unavailable => database_check.message.push_str("unavailable"),
        ActiveProfileLocks::NoActiveProfile => database_check.message.push_str("no active profile"),
        ActiveProfileLocks::Count(count) => database_check.message.push_str(&count.to_string()),
    }
    checks.push(database_check);

    // Installer recovery state.
    let staging = entries(&paths.staging_dir());
    let trash = entries(&paths.trash_dir());
    let pending = db.pending_installs.unwrap_or(0)
        + db.pending_applies.unwrap_or(0)
        + staging.unwrap_or(0)
        + trash.unwrap_or(0);
    checks.push(if pending == 0 {
        check("recovery", "ok", "no interrupted install, removal or apply")
    } else {
        check(
            "recovery",
            "warn",
            format!(
                "{} journalled install(s)/removal(s), {} staging and {} trash entr(ies), recovered at the next start; {} interrupted apply(s){}",
                db.pending_installs.unwrap_or(0),
                staging.unwrap_or(0),
                trash.unwrap_or(0),
                db.pending_applies.unwrap_or(0),
                if db.pending_applies.unwrap_or(0) > 0 {
                    ", run `glint recover` to undo"
                } else {
                    ""
                }
            ),
        )
    });

    // The core.
    let probe = probe_core(paths, client);
    checks.push(match probe.state {
        "running" => check(
            "core",
            "ok",
            format!(
                "core running (pid {}){}",
                probe.pid.unwrap_or(0),
                turned_away(probe.connections)
            ),
        ),
        "not-running" => check(
            "core",
            "warn",
            "no core is running: state commands work offline, nothing is presented",
        ),
        _ => check(
            "core",
            "fail",
            format!(
                "a core holds the instance lock but does not answer ({})",
                probe
                    .error
                    .as_ref()
                    .map_or("no endpoint", |(code, _)| code.as_str())
            ),
        ),
    });
    let snapshot = probe.snapshot.as_ref().map(|s| &s.snapshot);
    let capabilities = snapshot.and_then(|s| s.capabilities.as_ref());
    checks.push(match capabilities {
        None => check("capabilities", "warn", "unknown: no core is answering"),
        Some(caps) if caps.discovery_error.is_some() => check(
            "capabilities",
            "fail",
            format!(
                "discovery failed ({}); nothing is usable",
                caps.discovery_error
                    .as_deref()
                    .filter(|code| known_discovery_code(code))
                    .unwrap_or("<redacted>")
            ),
        ),
        Some(caps) if caps.usable == 0 => check(
            "capabilities",
            "warn",
            format!(
                "adapter {} advertises no usable capability; surfaces are skipped",
                caps.adapter
            ),
        ),
        Some(caps) => check(
            "capabilities",
            "ok",
            format!(
                "adapter {}: {} of {} usable",
                caps.adapter, caps.usable, caps.advertised
            ),
        ),
    });
    let presented = snapshot.and_then(|s| s.theme.as_ref());
    if let Some(theme) = presented
        && let Some(reason) = &theme.fallback_reason
    {
        checks.push(check(
            "theme",
            "warn",
            format!("the bundled default theme is presented ({reason})"),
        ));
    } else if presented.is_some() {
        checks.push(check("theme", "ok", "the active theme is presented"));
    }

    checks.extend(webview.map(webview_check));

    let active = glint_storage::read_active_theme(paths);
    let overall = checks
        .iter()
        .map(|c| c.status)
        .max_by_key(|s| rank(s))
        .unwrap_or("ok");
    let warnings: Vec<Value> = snapshot.map_or_else(Vec::new, |s| {
        s.warnings
            .iter()
            .map(|w| json!({ "stage": w.stage, "code": w.code, "message": w.message }))
            .collect()
    });
    let data = json!({
        "redacted": !sensitive,
        "overall": overall,
        "checks": checks_json(&checks),
        "system": system_json(),
        "versions": versions_json(&probe),
        "paths": {
            "source": if std::env::var_os(glint_storage::HOME_OVERRIDE_ENV).is_some_and(|v| !v.is_empty()) {
                "glint-home"
            } else {
                "os"
            },
            "config": dir_json(paths.config_dir()),
            "data": dir_json(paths.data_dir()),
            "cache": dir_json(paths.cache_dir()),
        },
        "storage": {
            "database": {
                "present": db.present,
                "readable": db.readable,
                "schemaVersion": db.schema_version,
                "latestSchemaVersion": latest,
                "quickCheck": db.quick_check,
                "error": db.error,
            },
            "activeRecord": paths.active_record_file().is_file(),
            "packages": db.packages,
            "profiles": db.profiles,
            "pins": db.pins,
        },
        "installer": {
            "pendingInstalls": db.pending_installs,
            "pendingApplies": db.pending_applies,
            "stagingEntries": staging,
            "trashEntries": trash,
        },
        "core": core_json(&probe),
        "capabilities": capabilities.map_or(Value::Null, |caps| json!({
            "adapter": caps.adapter,
            "generation": caps.generation,
            "advertised": caps.advertised,
            "usable": caps.usable,
            "discoveryError": caps.discovery_error,
            "providers": providers_json(caps),
        })),
        "renderer": renderer_json(webview),
        "protocols": protocols_json(wayland),
        "theme": {
            "active": active_json(active.as_ref()),
            "presented": presented_json(&probe),
        },
        "warnings": warnings,
        "privacy": privacy_json(sensitive, &redactor),
    });

    let mut text = format!("glint doctor: {overall}\n");
    for c in &checks {
        text.push_str(&format!("  [{:<4}] {:<12} {}\n", c.status, c.id, c.message));
    }
    text.push_str(&providers_text(capabilities));
    text.push_str(&wayland_text(wayland));
    text.push_str(&format!("  data dir {}\n", paths.data_dir().display()));
    if sensitive {
        text.push_str("Sensitive values are included; share this output with care.");
    } else {
        text.push_str(
            "Redacted: user name, home and Glint paths and computer name are replaced; \
             SSIDs, window titles and tokens are never collected.",
        );
    }
    Findings {
        data,
        text,
        sensitive,
        redactor,
    }
}

fn checks_json(checks: &[Check]) -> Value {
    Value::Array(
        checks
            .iter()
            .map(|c| json!({ "id": c.id, "status": c.status, "message": c.message }))
            .collect(),
    )
}

/// `minimum` is the oldest version that may run other people's themes (RND-010).
fn renderer_json(webview: Option<&WebView>) -> Value {
    let Some(webview) = webview else {
        return json!({
            "backend": "headless", "webview": "not-implemented",
            "version": Value::Null, "minimum": Value::Null, "state": "none",
        });
    };
    let [major, minor, patch] = webview.engine.floor();
    let version = webview.version.as_ref().ok();
    json!({
        "backend": if version.is_some() { "native" } else { "headless" },
        "webview": webview.engine.name(),
        "version": version,
        "minimum": format!("{major}.{minor}.{patch}"),
        "state": match version {
            None => "missing",
            Some(version) if webview.engine.check(version).is_err() => "outdated",
            Some(_) => "supported",
        },
    })
}

fn webview_check(webview: &WebView) -> Check {
    match &webview.version {
        Err(why) => check("renderer", "warn", why.clone()),
        Ok(version) => match webview.engine.check(version) {
            Err(outdated) => check("renderer", "warn", outdated.to_string()),
            Ok(()) => check(
                "renderer",
                "ok",
                format!("{} {version}", webview.engine.name()),
            ),
        },
    }
}

/// Every provider the host adapter advertises, by its registered name.
fn providers_json(capabilities: &CapabilitySummary) -> Value {
    capabilities
        .states
        .iter()
        .filter(|provider| registry::is_registered(&provider.id))
        .map(|provider| json!({ "id": provider.id, "state": provider.state }))
        .collect()
}

fn providers_text(capabilities: Option<&CapabilitySummary>) -> String {
    let Some(capabilities) = capabilities else {
        return "  providers: unknown, no core is answering\n".to_owned();
    };
    let named: Vec<String> = capabilities
        .states
        .iter()
        .filter(|provider| registry::is_registered(&provider.id))
        .map(|provider| format!("{} ({})", provider.id, known_state(&provider.state)))
        .collect();
    format!(
        "  providers: {}\n",
        if named.is_empty() {
            "none".to_owned()
        } else {
            named.join(", ")
        }
    )
}

fn known_state(state: &str) -> &str {
    if known_provider_state(state) {
        state
    } else {
        "<redacted>"
    }
}

/// The version of each protocol a shell needs; `None` for one that is not
/// advertised.
fn wayland_versions(globals: &[(String, u32)]) -> Vec<(&'static str, &'static str, Option<u32>)> {
    WAYLAND_PROTOCOLS
        .iter()
        .map(|(interface, purpose)| {
            let version = globals
                .iter()
                .filter(|(name, version)| name == interface && *version > 0)
                .map(|(_, version)| *version)
                .max();
            (*interface, *purpose, version)
        })
        .collect()
}

fn wayland_text(wayland: Option<&WaylandRegistry>) -> String {
    match wayland {
        None => String::new(),
        Some(Err(error)) => format!(
            "  wayland: the compositor's protocols cannot be read ({})\n",
            error.code().as_str()
        ),
        Some(Ok(globals)) => {
            let mut text = "  wayland protocols:\n".to_owned();
            for (interface, purpose, version) in wayland_versions(globals) {
                let version =
                    version.map_or_else(|| "not offered".to_owned(), |v| format!("version {v}"));
                text.push_str(&format!("    {interface}: {version}, for {purpose}\n"));
            }
            text
        }
    }
}

fn protocols_json(wayland: Option<&WaylandRegistry>) -> Value {
    let protocols: Vec<Value> = match wayland {
        Some(Ok(globals)) => wayland_versions(globals)
            .into_iter()
            .map(|(interface, _, version)| json!({ "interface": interface, "version": version }))
            .collect(),
        _ => Vec::new(),
    };
    json!({
        "ipc": {
            "transport": Transport::current().as_str(),
            "apiVersions": { "min": SUPPORTED_VERSIONS.min, "max": SUPPORTED_VERSIONS.max },
        },
        "wayland": match wayland {
            Some(Ok(_)) => "observed",
            Some(Err(_)) => "failed",
            None if cfg!(any(windows, target_os = "macos")) => "not-applicable",
            None => "not-checked",
        },
        "waylandError": wayland
            .and_then(|registry| registry.as_ref().err())
            .map(|error| error.code().as_str()),
        "waylandProtocols": protocols,
    })
}

/// The support bundle of a finished `glint doctor` report. A shared file is
/// always redacted, even when the report itself was not.
pub fn support_bundle(data: &Value, redactor: &Redactor) -> Vec<u8> {
    let mut report = if data["redacted"] == Value::Bool(true) {
        data.clone()
    } else {
        redactor.value(data.clone())
    };
    report["redacted"] = Value::Bool(true);
    report["privacy"]["redacted"] = Value::Bool(true);
    // The recipient doesn't need the sender's transfer directory or filename.
    report["bundle"] = Value::Null;
    let bundle = json!({
        "kind": "glint-support-bundle",
        "bundleVersion": 1,
        "glintVersion": env!("CARGO_PKG_VERSION"),
        "report": report,
    });
    let mut bytes = serde_json::to_vec_pretty(&bundle).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// `glint status`: the core, the active and presented theme and the installed
/// count.
pub fn status(paths: &GlintPaths, client: ClientOptions, sensitive: bool) -> Findings {
    let redactor = Redactor::for_user(Some(paths));
    let probe = probe_core(paths, client);
    let db = inspect_database(paths, false);
    let active = glint_storage::read_active_theme(paths);
    let installed = probe
        .snapshot
        .as_ref()
        .and_then(|s| s.snapshot.state.as_ref())
        .map(|s| s.installed_packages)
        .or(db.packages);
    let warnings = probe
        .snapshot
        .as_ref()
        .map_or(0, |s| s.snapshot.warnings.len());
    let data = json!({
        "redacted": !sensitive,
        "core": core_json(&probe),
        "theme": {
            "active": active_json(active.as_ref()),
            "presented": presented_json(&probe),
        },
        "packages": { "installed": installed },
        "warnings": warnings,
        "dataDir": if sensitive {
            Value::from(paths.data_dir().display().to_string())
        } else {
            Value::Null
        },
    });
    let mut text = match probe.state {
        "running" => format!(
            "core: running (pid {}, {})\n",
            probe.pid.unwrap_or(0),
            probe
                .snapshot
                .as_ref()
                .map(|s| s.snapshot.lifecycle.as_str())
                .filter(|state| known_lifecycle(state))
                .unwrap_or("unknown")
        ),
        "not-running" => "core: not running (state commands work offline)\n".to_owned(),
        _ => format!(
            "core: unreachable ({})\n",
            probe
                .error
                .as_ref()
                .map_or("no endpoint", |(code, _)| code.as_str())
        ),
    };
    match &active {
        Some(active) => text.push_str(&format!(
            "active: profile {} release {}\n",
            active.profile_id,
            &active.package_digest[..12.min(active.package_digest.len())]
        )),
        None => text.push_str("active: none\n"),
    }
    if let Some(theme) = probe
        .snapshot
        .as_ref()
        .and_then(|s| s.snapshot.theme.as_ref())
    {
        text.push_str(&format!(
            "presented: {} {} ({})\n",
            theme.theme_id,
            theme.version,
            if known_origin(&theme.origin) {
                &theme.origin
            } else {
                "<redacted>"
            }
        ));
        text.push_str(&resolution_text(&theme.resolution));
    }
    text.push_str(&format!(
        "installed: {}",
        installed.map_or_else(|| "unknown".to_owned(), |n| n.to_string())
    ));
    if warnings > 0 {
        text.push_str(&format!("\nwarnings: {warnings} (see `glint doctor`)"));
    }
    Findings {
        data,
        text,
        sensitive,
        redactor,
    }
}
