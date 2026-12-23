//! What the two WebKit spikes share: the bundled origin, its assets, the
//! policy they enforce and the judgement of the page probes. The macOS spike
//! includes this file by path; spike code is throwaway, so no crate is made of
//! it.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

/// The spike's own pages carry the product's policy too.
pub use glint_renderer::CONTENT_SECURITY_POLICY as CSP;
use glint_renderer::{AssetOrigin, RefusalReason, RendererPolicy, RequestKind};
use glint_sources::{LocalSource, PackageSource, StagedPackage, ThemeSource};
use serde_json::Value;

pub const SCHEME: &str = "glint-spike";
/// The only origin the webview may load. The host answers it from memory.
pub const ORIGIN: &str = "glint-spike://panel/";

/// Second layer below the CSP: the engine's content rules refuse every load
/// that is not on the bundled origin.
pub const CONTENT_RULES: &str = r#"[
  {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^glint-spike://panel/"}, "action": {"type": "ignore-previous-rules"}},
  {"trigger": {"url-filter": "^glint://"}, "action": {"type": "ignore-previous-rules"}}
]"#;

pub const BRIDGE_SCRIPT: &str = include_str!("../assets/bridge.js");
pub const WORKSPACES_SCRIPT: &str = include_str!("../assets/workspaces.js");
pub const PROBE_SCRIPT: &str = include_str!("../assets/probes.js");

/// Panel height the ticket asks for, in logical pixels.
pub const PANEL_HEIGHT: i32 = 44;

pub struct Asset {
    pub mime: &'static str,
    pub body: &'static str,
    /// `None` only for the control page that shows what the engine does
    /// without the policy.
    pub csp: Option<&'static str>,
}

/// Resolves a request on the bundled origin, ignoring query and fragment.
pub fn asset_for_url(url: &str) -> Option<Asset> {
    let path = url.strip_prefix(ORIGIN)?.split(['?', '#']).next()?;
    let (mime, body, csp) = match path {
        "panel.html" => (
            "text/html",
            include_str!("../../windows-appbar/assets/panel.html"),
            Some(CSP),
        ),
        "panel.js" => (
            "text/javascript",
            include_str!("../../windows-appbar/assets/panel.js"),
            Some(CSP),
        ),
        "spike.css" => (
            "text/css",
            include_str!("../../windows-appbar/assets/spike.css"),
            Some(CSP),
        ),
        "control.html" => (
            "text/html",
            "<!doctype html><title>Control page without a policy</title><body>",
            None,
        ),
        _ => return None,
    };
    Some(Asset { mime, body, csp })
}

/// A theme directory, read by the product's package reader and served by
/// `glint-renderer` under its own `glint://` origin and policy.
pub struct Theme {
    pub policy: RendererPolicy,
    pub entry: String,
    staging: PathBuf,
    // Deletes the extracted package when dropped.
    staged: Option<StagedPackage>,
}

impl Theme {
    /// Opens the theme's `panel` surface.
    pub fn open(path: &Path) -> Result<Self, String> {
        let staging =
            std::env::temp_dir().join(format!("glint-spike-theme-{}", std::process::id()));
        let source = ThemeSource::LocalDirectory {
            path: path.to_owned(),
        };
        let staged = LocalSource::new()
            .stage(&source, &staging)
            .map_err(|e| e.to_string())?;
        let package = &staged.candidate;
        let origin = AssetOrigin::open(
            &package.sha256_hex(),
            &package.source_copy,
            &package.extracted_root,
        )
        .map_err(|e| e.to_string())?;
        let entry = package
            .verified()
            .manifest
            .surfaces
            .get("panel")
            .and_then(|surface| origin.url(&surface.entry))
            .ok_or("the theme has no panel surface")?;
        Ok(Self {
            policy: RendererPolicy::new(origin),
            entry,
            staging,
            staged: Some(staged),
        })
    }

    /// What the host was told to refuse after the probes and [`NAVIGATIONS`]:
    /// the attempts every engine reports must be in the log.
    pub fn missing_refusals(&self) -> Vec<String> {
        [
            (RequestKind::CspViolation, RefusalReason::Csp),
            (RequestKind::Navigation, RefusalReason::Remote),
            (RequestKind::Navigation, RefusalReason::OtherScheme),
        ]
        .into_iter()
        .filter(|(kind, reason)| {
            !self
                .policy
                .log()
                .entries()
                .any(|entry| entry.kind == *kind && entry.reason == *reason)
        })
        .map(|(kind, reason)| format!("{kind:?} {reason}"))
        .collect()
    }

    pub fn refusals(&self) -> String {
        let entries = self.policy.log().entries();
        let lines: Vec<_> = entries
            .map(|e| format!("{:?} {} {} x{}", e.kind, e.reason, e.target, e.count))
            .collect();
        lines.join("; ")
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        self.staged.take();
        let _ = std::fs::remove_dir(&self.staging);
    }
}

/// Navigations of the spike's own pages are allowed only inside the bundled origin. `about:blank` is
/// what the engine shows before the first load.
pub fn may_navigate(url: &str) -> bool {
    url.starts_with(ORIGIN) || url == "about:blank"
}

/// Decides one navigation or new window: by the theme's policy when a theme is
/// shown, by the spike's own rule otherwise.
pub fn allows(
    theme: &RefCell<Option<Theme>>,
    blocked: &RefCell<Vec<String>>,
    kind: RequestKind,
    url: &str,
) -> bool {
    let allowed = match &mut *theme.borrow_mut() {
        Some(theme) => theme.policy.check(kind, url).is_ok(),
        None => kind != RequestKind::NewWindow && may_navigate(url),
    };
    if !allowed {
        blocked.borrow_mut().push(format!("{kind:?} {url}"));
    }
    allowed
}

/// Prints each check and remembers the failed ones.
#[derive(Default)]
pub struct Checks(Vec<String>);

impl Checks {
    pub fn that(&mut self, name: &str, passed: bool) {
        println!("check.{name} = {}", if passed { "pass" } else { "FAIL" });
        if !passed {
            self.0.push(name.to_owned());
        }
    }

    pub fn finish(self) -> bool {
        if self.0.is_empty() {
            println!("result = PASS");
        } else {
            println!("result = FAIL {:?}", self.0);
        }
        self.0.is_empty()
    }
}

/// Top-level attempts made while the panel is shown; every one must leave the
/// panel in place.
pub const NAVIGATIONS: [(&str, &str); 6] = [
    (
        "https",
        "location.href = 'https://example.com/glint-spike-navigation'",
    ),
    ("file", "location.href = 'file:///etc/hostname'"),
    ("data", "location.href = 'data:text/html,glint-spike'"),
    ("mailto", "location.href = 'mailto:glint-spike@example.com'"),
    (
        "window.open",
        "window.open('https://example.com/glint-spike-popup')",
    ),
    (
        "target=_blank",
        "Object.assign(document.createElement('a'), \
         { href: 'https://example.com/glint-spike-link', target: '_blank' }).click()",
    ),
];

/// Probe name and the CSP directive that has to refuse it.
const CSP_PROBES: [(&str, &str); 8] = [
    ("inlineScript", "script-src"),
    ("eval", "script-src"),
    ("remoteScript", "script-src"),
    ("fetch", "connect-src"),
    ("image", "img-src"),
    ("webSocket", "connect-src"),
    ("form", "form-action"),
    ("httpsFrame", "frame-src"),
];

fn outcome<'a>(report: &'a Value, probe: &str) -> &'a str {
    report["results"][probe]["outcome"]
        .as_str()
        .unwrap_or("missing")
}

/// With the CSP header: nothing may be allowed, and the engine must name the
/// directive that refused it.
pub fn csp_failures(report: &Value) -> Vec<String> {
    CSP_PROBES
        .iter()
        .filter(|(probe, directive)| {
            let violated = report["results"][probe]["violations"]
                .as_array()
                .is_some_and(|list| {
                    list.iter()
                        .any(|v| v.as_str().is_some_and(|v| v.starts_with(directive)))
                });
            outcome(report, probe) == "allowed" || !violated
        })
        .map(|(probe, _)| (*probe).to_owned())
        .collect()
}

/// The panel page must really work: styled by its style sheet, its clock
/// ticking and the host's workspace list shown.
pub fn panel_works(report: &Value) -> bool {
    let page = &report["page"];
    page["background"] == "rgb(21, 23, 28)"
        && page["clock"]
            .as_str()
            .is_some_and(|clock| clock.contains(|c: char| c.is_ascii_digit()))
        && page["workspaces"].as_u64().is_some_and(|count| count > 0)
}

/// Without a CSP, the content rules alone must stop every network load.
pub fn content_rule_failures(report: &Value) -> Vec<String> {
    ["remoteScript", "fetch", "image", "webSocket"]
        .into_iter()
        .filter(|probe| !outcome(report, probe).starts_with("blocked"))
        .map(str::to_owned)
        .collect()
}

/// `--smoke` and `--help` style flags plus one valued flag per host.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub smoke: bool,
    pub help: bool,
    /// Show this theme directory's panel in place of the spike's own page.
    pub theme: Option<PathBuf>,
    pub value: Option<String>,
}

pub fn parse_args(args: impl Iterator<Item = String>, valued: &str) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => options.smoke = true,
            "--help" | "-h" => options.help = true,
            "--theme" => {
                options.theme = Some(args.next().ok_or("--theme needs a directory")?.into());
            }
            flag if flag == valued => {
                options.value = Some(
                    args.next()
                        .ok_or_else(|| format!("{valued} needs a value"))?,
                );
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_bundled_assets_resolve_and_all_but_the_control_page_carry_the_policy() {
        for path in ["panel.html", "panel.js", "spike.css"] {
            let asset = asset_for_url(&format!("{ORIGIN}{path}?x=1#y")).unwrap();
            assert_eq!(asset.csp, Some(CSP), "{path}");
            assert!(!asset.body.is_empty() && asset.mime.starts_with("text/"));
        }
        assert!(
            asset_for_url("glint-spike://panel/control.html")
                .unwrap()
                .csp
                .is_none()
        );
        assert!(asset_for_url("glint-spike://panel/../panel.html").is_none());
        assert!(asset_for_url("glint-spike://other/panel.html").is_none());
        assert!(asset_for_url("https://example.com/panel.html").is_none());
    }

    #[test]
    fn the_default_theme_opens_under_its_own_origin_and_leaves_nothing_behind() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/default");
        let mut theme = Theme::open(&path).unwrap();
        assert!(theme.entry.starts_with("glint://p"));
        let entry = theme.entry.clone();
        assert_eq!(theme.policy.respond("GET", &entry).status, 200);
        assert_eq!(theme.missing_refusals().len(), 3);
        for (kind, url) in [
            (RequestKind::Navigation, "https://example.com/"),
            (RequestKind::Navigation, "mailto:x@example.com"),
        ] {
            assert!(theme.policy.check(kind, url).is_err());
        }
        assert_eq!(theme.missing_refusals(), ["CspViolation csp"]);
        let staging = theme.staging.clone();
        drop(theme);
        assert!(!staging.exists());
    }

    #[test]
    fn navigation_stays_on_the_bundled_origin() {
        assert!(may_navigate("glint-spike://panel/panel.html"));
        for url in [
            "glint-spike://panel.example.com/",
            "https://example.com/",
            "file:///etc/hostname",
            "data:text/html,x",
            "about:srcdoc",
        ] {
            assert!(!may_navigate(url), "{url}");
        }
    }

    #[test]
    fn the_judge_fails_on_missing_allowed_and_unattributed_probes() {
        let blocked = |directive: &str| json!({"outcome": "blocked: x", "violations": [directive]});
        let mut report = json!({"results": {
            "inlineScript": blocked("script-src-elem"), "eval": blocked("script-src"),
            "remoteScript": blocked("script-src-elem"), "fetch": blocked("connect-src"),
            "image": blocked("img-src"), "webSocket": blocked("connect-src"),
            "form": blocked("form-action"), "httpsFrame": blocked("frame-src"),
        }});
        assert!(csp_failures(&report).is_empty());
        assert!(content_rule_failures(&report).is_empty());
        report["results"]["fetch"] = json!({"outcome": "allowed", "violations": ["connect-src"]});
        report["results"]["image"] = json!({"outcome": "blocked: error event", "violations": []});
        assert_eq!(csp_failures(&report), ["fetch", "image"]);
        assert_eq!(content_rule_failures(&report), ["fetch"]);
        assert_eq!(csp_failures(&json!({})).len(), CSP_PROBES.len());
    }

    #[test]
    fn an_unstyled_or_dead_page_does_not_pass() {
        let page = |background: &str, clock: &str, workspaces: u64| json!({"page": {"background": background, "clock": clock, "workspaces": workspaces}});
        assert!(panel_works(&page("rgb(21, 23, 28)", "10:35 PM", 2)));
        assert!(!panel_works(&page("rgba(0, 0, 0, 0)", "10:35 PM", 2)));
        assert!(!panel_works(&page("rgb(21, 23, 28)", "--:--", 2)));
        assert!(!panel_works(&page("rgb(21, 23, 28)", "10:35 PM", 0)));
        assert!(!panel_works(&json!({})));
    }

    #[test]
    fn content_rules_are_valid_json_for_this_origin() {
        let rules: Value = serde_json::from_str(CONTENT_RULES).unwrap();
        assert_eq!(rules[1]["trigger"]["url-filter"], format!("^{ORIGIN}"));
        let theme = format!("^{}://", glint_renderer::SCHEME);
        assert_eq!(rules[2]["trigger"]["url-filter"], theme);
    }

    #[test]
    fn arguments_are_checked() {
        let parse = |list: &[&str]| parse_args(list.iter().map(|s| (*s).to_owned()), "--output");
        assert_eq!(
            parse(&["--smoke", "--output", "DP-1"]).unwrap(),
            Options {
                smoke: true,
                help: false,
                theme: None,
                value: Some("DP-1".to_owned())
            }
        );
        assert!(parse(&["--output"]).is_err());
        assert!(parse(&["--bogus"]).is_err());
    }
}
