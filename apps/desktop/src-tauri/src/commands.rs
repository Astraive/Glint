// Shared with build.rs through `include!`, so the list the capability file is
// checked against and the list the window answers cannot drift apart.

/// Every command the manager window may call. Each one needs an explicit
/// permission in `capabilities/main.json` and a case in
/// `tests/security_allowlist.rs`.
pub const COMMANDS: &[&str] = &[
    "daemon_status",
    "daemon_ping",
    "watch_files",
    "offer_file",
    "forget_file",
    "theme_list",
    "theme_review",
    "theme_import",
    "theme_use",
    "theme_pin",
    "theme_remove",
    "theme_export",
    "theme_revert",
    "safe_mode",
    "recover_apply",
    "profile_list",
    "profile_create",
    "profile_set_surface",
    "profile_use",
    "profile_inspect",
    "profile_save",
    "discover_list",
    "discover_preview",
    "discover_get",
    "core_stop",
    "system_report",
    "save_report",
    "preview_open",
    "preview_state",
    "preview_toggle",
    "preview_place",
    "preview_focus",
    "preview_close",
];
