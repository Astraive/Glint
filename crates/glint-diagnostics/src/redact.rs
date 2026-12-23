//! Redaction of diagnostics (CLI-003).
//!
//! `glint doctor` and `glint status` redact by default. Two layers:
//!
//! 1. **Not collected.** Diagnostics never read SSIDs, window titles,
//!    access tokens, environment variables beyond the few session hints
//!    listed in `docs/cli/reference.md`, or package contents. There is
//!    nothing to leak.
//! 2. **Replaced.** Free-form strings of the finished report (JSON values and the
//!    human text) has the user-identifying values replaced by stable
//!    placeholders, longest first: the Glint roots (`<glint-config>`,
//!    `<glint-data>`, `<glint-cache>`, `<glint-home>`), the user's home
//!    directory (`<home>`), the user name (`<user>`) and the computer name
//!    (`<host>`). Paths match case-insensitively and with either slash;
//!    values shorter than three characters are not replaced (they would
//!    mangle unrelated text) and are listed as not redacted instead.
//!
//! Confirmed sensitive terminal/JSON output skips layer 2. Bundles never do.

use std::fs;
use std::path::Path;

use glint_storage::GlintPaths;
use serde_json::Value;

/// The shortest value that is replaced.
const MIN_LEN: usize = 3;

// Only these project-recognized XDG desktop families may enter a report.
// A hint identifies neither an active compositor process nor protocol support.
const DESKTOP_HINTS: &[&str] = &["gnome", "hyprland", "kde", "niri", "sway"];

pub(crate) fn desktop_hint(value: &str) -> Option<&'static str> {
    let mut hint = None;
    for part in value.split(':').map(str::trim) {
        if let Some(label) = DESKTOP_HINTS
            .iter()
            .copied()
            .find(|label| part.eq_ignore_ascii_case(label))
        {
            if hint.is_some_and(|previous| previous != label) {
                return None;
            }
            hint = Some(label);
        }
    }
    hint
}

/// Replaces user-identifying substrings with placeholders.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// `(needle case-mapped, placeholder)`, longest needle first.
    rules: Vec<(String, &'static str)>,
    /// Kinds of value that were too short to replace safely.
    skipped: Vec<&'static str>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

impl Redactor {
    /// A redactor for this user and these Glint paths.
    pub fn for_user(paths: Option<&GlintPaths>) -> Self {
        let mut redactor = Self::default();
        if let Some(paths) = paths {
            for (root, placeholder) in [
                (paths.config_dir(), "<glint-config>"),
                (paths.data_dir(), "<glint-data>"),
                (paths.cache_dir(), "<glint-cache>"),
            ] {
                redactor.add_path(root, placeholder);
                // An error can name the place a link or a mapped drive leads
                // to: SQLite gets the canonical path (INS-010).
                if let Ok(real) = fs::canonicalize(root) {
                    redactor.add_path(&real, placeholder);
                }
            }
        }
        if let Some(home) = env(glint_storage::HOME_OVERRIDE_ENV) {
            redactor.add_path(Path::new(&home), "<glint-home>");
        }
        for name in ["USERPROFILE", "HOME"] {
            if let Some(home) = env(name) {
                redactor.add_path(Path::new(&home), "<home>");
            }
        }
        for name in ["USERNAME", "USER", "LOGNAME"] {
            if let Some(user) = env(name) {
                redactor.add("user name", &user, "<user>");
            }
        }
        for name in ["COMPUTERNAME", "HOSTNAME"] {
            if let Some(host) = env(name) {
                redactor.add("computer name", &host, "<host>");
            }
        }
        redactor
            .rules
            .sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        redactor.rules.dedup_by(|a, b| a.0 == b.0);
        redactor
    }

    fn add_path(&mut self, path: &Path, placeholder: &'static str) {
        let text = path.to_string_lossy();
        let trimmed = text.trim_end_matches(['/', '\\']);
        self.add("path", trimmed, placeholder);
        self.add("path", &trimmed.replace('\\', "/"), placeholder);
        self.add("path", &trimmed.replace('/', "\\"), placeholder);
        // `\\?\C:\...` verbatim forms of the same path.
        if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
            self.add("path", rest, placeholder);
        } else if cfg!(windows) && trimmed.as_bytes().get(1) == Some(&b':') {
            self.add("path", &format!(r"\\?\{trimmed}"), placeholder);
        }
    }

    fn add(&mut self, kind: &'static str, value: &str, placeholder: &'static str) {
        if value.chars().count() < MIN_LEN {
            if !self.skipped.contains(&kind) {
                self.skipped.push(kind);
            }
            return;
        }
        self.rules
            .push((value.chars().flat_map(fold_scalar).collect(), placeholder));
    }

    /// Kinds of value left unredacted because they were too short.
    pub fn skipped(&self) -> &[&'static str] {
        &self.skipped
    }

    /// `text` with every rule applied (case-insensitive).
    pub fn text(&self, text: &str) -> String {
        let mut parts = vec![Part::Original(text)];
        let mut next = Vec::new();
        for (needle, placeholder) in &self.rules {
            for part in parts.drain(..) {
                match part {
                    Part::Original(text) => split_ignore_case(text, needle, placeholder, &mut next),
                    Part::Placeholder(_) => next.push(part),
                }
            }
            std::mem::swap(&mut parts, &mut next);
        }
        let mut out = String::with_capacity(text.len());
        for part in parts {
            match part {
                Part::Original(text) | Part::Placeholder(text) => out.push_str(text),
            }
        }
        out
    }

    /// Scrub diagnostic display strings, never JSON keys or machine values.
    pub fn value(&self, mut value: Value) -> Value {
        self.scrub(&mut value, "", "");
        value
    }

    fn scrub(&self, value: &mut Value, parent: &str, field: &str) {
        match value {
            Value::String(text) => match machine_value(parent, field, text) {
                Machine::Keep => {}
                Machine::Display => *text = self.text(text),
                Machine::Mask(replacement) => *text = replacement.to_owned(),
                Machine::Omit => *value = Value::Null,
            },
            Value::Array(items) => {
                for item in items {
                    self.scrub(item, parent, field);
                }
            }
            Value::Object(object) => {
                // These two nullable records have required, non-null typed fields.
                // Drop an invalid record rather than invent a digest or an origin.
                if parent == "theme"
                    && ((field == "active"
                        && object
                            .get("digest")
                            .and_then(Value::as_str)
                            .is_none_or(|v| glint_storage::validate_digest(v).is_err()))
                        || (field == "presented"
                            && !object
                                .get("origin")
                                .and_then(Value::as_str)
                                .is_some_and(known_origin)))
                {
                    *value = Value::Null;
                    return;
                }
                for (key, item) in object {
                    self.scrub(item, field, key);
                }
            }
            _ => {}
        }
    }
}

enum Machine {
    Keep,
    Display,
    Mask(&'static str),
    Omit,
}

fn known_stage(value: &str) -> bool {
    glint_core::BootStage::ALL
        .iter()
        .any(|stage| stage.as_str() == value)
}

pub(crate) fn known_lifecycle(value: &str) -> bool {
    matches!(value, "created" | "ready" | "stopping" | "stopped")
        || value.split_once(':').is_some_and(|(state, stage)| {
            matches!(state, "starting" | "failed") && known_stage(stage)
        })
}

pub(crate) fn known_origin(value: &str) -> bool {
    matches!(value, "installed" | "bundled-default")
}

pub(crate) fn known_discovery_code(value: &str) -> bool {
    glint_platform::CapabilityErrorCode::ALL
        .iter()
        .any(|code| code.as_str() == value)
}

/// `capability_state` in `glint-core` names these.
pub(crate) fn known_provider_state(value: &str) -> bool {
    matches!(value, "supported" | "read-only" | "experimental") || known_discovery_code(value)
}

fn known_warning_code(value: &str) -> bool {
    use glint_core::warnings::*;
    matches!(
        value,
        DATABASE_RECOVERED
            | RECOVERY_PERFORMED
            | PENDING_APPLY
            | ROLLBACK_INCOMPLETE
            | CONFIG_REJECTED
            | CONFIG_DIAGNOSTIC
            | CAPABILITIES_UNAVAILABLE
            | THEME_FALLBACK
            | SURFACE_SKIPPED
            | PROFILE_FINDING
            | PROFILE_RESOLUTION
            | LOCK_MIGRATION_OFFERED
            | LOCK_REPINNED
            | APPLIED_PARTIALLY
            | RESELECT_FAILED
            | SURFACE_FAILED
    )
}

/// New display strings default to redaction. IPC strings use their typed
/// vocabulary, not a pattern or a key name, to earn an exemption.
fn machine_value(parent: &str, field: &str, value: &str) -> Machine {
    use Machine::{Display, Keep, Mask, Omit};
    let (valid, otherwise) = match (parent, field) {
        ("core", "lifecycle") => (known_lifecycle(value), Omit),
        ("core", "daemon") => (matches!(value, "created" | "serving" | "stopped"), Omit),
        ("warnings", "stage") => (known_stage(value), Mask("<redacted>")),
        ("warnings", "code") => (known_warning_code(value), Mask("GLINT_REDACTED")),
        ("error", "code") => (
            glint_ipc::ErrorCode::ALL
                .iter()
                .any(|code| code.as_str() == value),
            Mask("GLINT_REDACTED"),
        ),
        ("capabilities", "discoveryError") => (known_discovery_code(value), Mask("<redacted>")),
        ("providers", "id") => (glint_platform::registry::is_registered(value), Omit),
        ("providers", "state") => (known_provider_state(value), Mask("<redacted>")),
        ("active" | "presented", "digest") => (glint_storage::validate_digest(value).is_ok(), Omit),
        ("presented", "origin") => (known_origin(value), Omit),
        ("", "overall") | ("checks", "status") => {
            (matches!(value, "ok" | "warn" | "fail"), Display)
        }
        ("checks", "id") => (
            matches!(
                value,
                "paths" | "database" | "recovery" | "core" | "capabilities" | "theme" | "renderer"
            ),
            Display,
        ),
        ("system", "os") => (value == std::env::consts::OS, Display),
        ("system", "family") => (value == std::env::consts::FAMILY, Display),
        ("system", "arch") => (value == std::env::consts::ARCH, Display),
        ("system", "session") => (
            matches!(
                value,
                "console"
                    | "remote-desktop"
                    | "wayland"
                    | "x11"
                    | "tty"
                    | "aqua"
                    | "other"
                    | "unknown"
            ),
            Display,
        ),
        ("system", "compositor") => (
            DESKTOP_HINTS.contains(&value) || matches!(value, "dwm" | "quartz"),
            Omit,
        ),
        ("system", "wayland") => (
            matches!(value, "not-applicable" | "detected" | "not-detected"),
            Display,
        ),
        ("versions", "glint") => (value == env!("CARGO_PKG_VERSION"), Display),
        ("paths", "source") => (matches!(value, "glint-home" | "os"), Display),
        ("core", "state") => (
            matches!(value, "running" | "not-running" | "unreachable"),
            Display,
        ),
        ("renderer", "backend") => (matches!(value, "headless" | "native"), Display),
        ("renderer", "webview") => (
            value == "not-implemented" || value == glint_renderer::Engine::WebView2.name(),
            Display,
        ),
        ("renderer", "version" | "minimum") => (
            value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.'),
            Display,
        ),
        ("renderer", "state") => (
            matches!(value, "none" | "missing" | "outdated" | "supported"),
            Display,
        ),
        ("ipc", "transport") => (matches!(value, "named-pipe" | "unix-socket"), Display),
        ("protocols", "wayland") => (
            matches!(
                value,
                "not-applicable" | "not-checked" | "observed" | "failed"
            ),
            Display,
        ),
        ("protocols", "waylandError") => (known_discovery_code(value), Mask("<redacted>")),
        ("waylandProtocols", "interface") => (crate::report::known_wayland_interface(value), Omit),
        ("privacy", "notCollected") => (
            matches!(
                value,
                "wifi-ssids"
                    | "window-titles"
                    | "access-tokens"
                    | "environment-variables"
                    | "package-contents"
            ),
            Display,
        ),
        ("privacy", "notRedacted") => (
            matches!(value, "path" | "user name" | "computer name"),
            Display,
        ),
        _ => return Display,
    };
    if valid { Keep } else { otherwise }
}

/// Map each original scalar independently. Lower then upper unifies both
/// forms of Greek sigma, without making a rule depend on its neighbors.
fn fold_scalar(ch: char) -> impl Iterator<Item = char> {
    ch.to_lowercase().flat_map(char::to_uppercase)
}

// Only generated placeholders are opaque to later rules. Identical text
// in the original report must still be redacted.
enum Part<'a> {
    Original(&'a str),
    Placeholder(&'static str),
}

/// Split original bytes around matches for the already case-mapped needle.
fn split_ignore_case<'a>(
    haystack: &'a str,
    needle: &str,
    placeholder: &'static str,
    out: &mut Vec<Part<'a>>,
) {
    if needle.is_empty() {
        out.push(Part::Original(haystack));
        return;
    }
    let mut offsets = Vec::new();
    let folded = if haystack.is_ascii() {
        haystack.to_ascii_uppercase()
    } else {
        // A case mapping can change byte length or expand one scalar into
        // several. Record offsets while producing the very same match buffer.
        let mut folded = String::with_capacity(haystack.len());
        for (original, ch) in haystack.char_indices() {
            offsets.push((folded.len(), original));
            folded.extend(fold_scalar(ch));
        }
        offsets.push((folded.len(), haystack.len()));
        folded
    };
    let mut last = 0;
    for (start, _) in folded.match_indices(needle) {
        let end = start + needle.len();
        let (start, end) = if offsets.is_empty() {
            (start, end)
        } else {
            let left = offsets.partition_point(|(folded, _)| *folded <= start) - 1;
            let right = offsets.partition_point(|(folded, _)| *folded < end);
            (offsets[left].1, offsets[right].1)
        };
        if start >= last {
            if start > last {
                out.push(Part::Original(&haystack[last..start]));
            }
            out.push(Part::Placeholder(placeholder));
        }
        last = last.max(end);
    }
    if last < haystack.len() {
        out.push(Part::Original(&haystack[last..]));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Redactor;

    fn redactor(rules: &[(&str, &'static str)]) -> Redactor {
        let mut redactor = Redactor::default();
        for (needle, placeholder) in rules {
            redactor.add("test", needle, placeholder);
        }
        redactor
            .rules
            .sort_by_key(|rule| std::cmp::Reverse(rule.0.len()));
        redactor
    }

    #[test]
    fn longest_rule_wins_and_case_is_ignored() {
        let r = redactor(&[
            (r"C:\Users\Alice", "<home>"),
            (r"C:\Users\Alice\AppData\Local\Glint\data", "<glint-data>"),
            ("alice", "<user>"),
        ]);
        assert_eq!(
            r.text(r"db at c:\users\alice\appdata\local\glint\data\glint.db by Alice"),
            r"db at <glint-data>\glint.db by <user>"
        );
        assert_eq!(r.text(r"C:\Users\ALICE\x"), r"<home>\x");
    }

    #[test]
    fn emitted_placeholders_are_not_redacted_again() {
        let r = redactor(&[("/fixture/cache", "<glint-cache>"), ("cache", "<user>")]);
        assert_eq!(
            r.text("/fixture/cache via cache"),
            "<glint-cache> via <user>"
        );
        assert_eq!(r.text("İ/fixture/cacheCACHE"), "İ<glint-cache><user>");
    }

    #[test]
    fn original_placeholder_like_text_is_still_redacted() {
        let r = redactor(&[("/fixture/cache", "<glint-cache>"), ("cache", "<user>")]);
        assert_eq!(r.text("<glint-cache>"), "<glint-<user>>");
    }

    #[test]
    fn longer_unicode_rules_win_even_when_a_shorter_rule_starts_earlier() {
        let r = redactor(&[
            ("AΣΣcache", "<home>"),
            ("xAΣΣ", "<host>"),
            ("cache", "<user>"),
        ]);
        assert_eq!(r.text("xaσςCACHEcache"), "x<home><user>");
    }

    #[test]
    fn values_are_redacted_recursively_and_short_values_are_reported() {
        let mut r = redactor(&[("secret-home", "<home>")]);
        r.add("user name", "ab", "<user>");
        assert_eq!(r.skipped(), ["user name"]);
        let value = r.value(json!({"a": ["x secret-home y"], "secret-home": 1, "n": 2}));
        assert_eq!(
            value,
            json!({"a": ["x <home> y"], "secret-home": 1, "n": 2})
        );
    }

    #[test]
    fn diagnostic_codes_digests_and_states_are_verified_values() {
        let r = redactor(&[
            ("core", "<user>"),
            ("abc", "<host>"),
            ("serving", "<user>"),
            ("open", "<user>"),
            ("failure", "<user>"),
            ("timeout", "<user>"),
        ]);
        let digest = "abcd".repeat(16);
        let data = json!({
            "theme": {"active": {"profile": "core", "digest": digest, "revision": 3}},
            "capabilities": {"discoveryError": "adapter-failure"},
            "core": {"daemon": "serving", "lifecycle": "starting:open-state", "error": {"code": "GLINT_IPC_TIMEOUT", "message": "CORE"}},
            "warnings": [{"stage": "open-state", "code": "GLINT_CORE_WARN_CONFIG_REJECTED", "message": "CORE"}],
        });
        let result = r.value(data.clone());
        assert_eq!(result["capabilities"], data["capabilities"]);
        assert_eq!(result["core"]["daemon"], "serving");
        assert_eq!(result["core"]["lifecycle"], "starting:open-state");
        assert_eq!(result["warnings"][0]["stage"], "open-state");
        assert_eq!(
            result["warnings"][0]["code"],
            "GLINT_CORE_WARN_CONFIG_REJECTED"
        );
        assert_eq!(result["core"]["error"]["code"], "GLINT_IPC_TIMEOUT");
        assert_eq!(result["core"]["error"]["message"], "<user>");
        assert_eq!(result["warnings"][0]["message"], "<user>");
        assert_eq!(result["theme"]["active"]["digest"], digest);
        assert_eq!(result["theme"]["active"]["revision"], 3);
        assert_eq!(result["theme"]["active"]["profile"], "<user>");
    }

    #[test]
    fn unknown_machine_values_do_not_gain_a_privacy_exemption() {
        let r = redactor(&[]);
        let sample = "fictional_fixture_label";
        let data = json!({
            "core": {"lifecycle": "starting:fictional_fixture_label", "daemon": sample,
                     "error": {"code": "GLINT_FICTIONAL_FIXTURE_LABEL"}},
            "warnings": [{"stage": sample, "code": "GLINT_FICTIONAL_FIXTURE_LABEL", "message": "Offline fixture"}],
            "capabilities": {"discoveryError": sample},
            "theme": {"active": {"digest": sample.repeat(4)},
                      "presented": {"origin": "installed", "digest": sample}},
        });
        let result = r.value(data);
        assert!(!result.to_string().to_lowercase().contains(sample));
        assert!(result["theme"]["active"].is_null());
        assert!(result["theme"]["presented"]["digest"].is_null());
        assert_eq!(result["warnings"][0]["message"], "Offline fixture");
        assert_eq!(
            r.value(json!({"theme":{"presented":{"origin":sample}}}))["theme"]["presented"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn unicode_case_matches_use_offsets_in_the_original_text() {
        let r = redactor(&[("Fictional", "<user>"), ("İstanbul", "<host>")]);
        assert_eq!(r.text("İtem: FICTIONAL"), "İtem: <user>");
        assert_eq!(r.text("host: İSTANBUL"), "host: <host>");
    }

    #[test]
    fn unicode_matches_do_not_depend_on_neighboring_letters() {
        let r = redactor(&[("AΣΣ", "<user>")]);
        // The exact fixture is followed by another letter. Its last sigma
        // must not fold differently than when the needle stands on its own.
        assert_eq!(r.text("AΣΣextra"), "<user>extra");
        assert_eq!(r.text("aσςextra"), "<user>extra");
    }

    #[test]
    fn a_match_after_a_non_ascii_prefix_keeps_the_prefix() {
        assert_eq!(redactor(&[("home", "<h>")]).text("İx home"), "İx <h>");
    }
}
