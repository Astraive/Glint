//! What the two WebKit spikes share: the bundled origin, its assets, the
//! policy they enforce and the judgement of the page probes. The macOS spike
//! includes this file by path; spike code is throwaway, so no crate is made of
//! it.

use serde_json::Value;

pub const SCHEME: &str = "glint-spike";
/// The only origin the webview may load. The host answers it from memory.
pub const ORIGIN: &str = "glint-spike://panel/";

/// The policy SPK-001 used, sent as a response header with every asset.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'";

/// Second layer below the CSP: the engine's content rules refuse every load
/// that is not on the bundled origin.
pub const CONTENT_RULES: &str = r#"[
  {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^glint-spike://panel/"}, "action": {"type": "ignore-previous-rules"}}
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

/// Navigations are allowed only inside the bundled origin. `about:blank` is
/// what the engine shows before the first load.
pub fn may_navigate(url: &str) -> bool {
    url.starts_with(ORIGIN) || url == "about:blank"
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
    /// Linux only: reload the page when the output's scale changes.
    pub reload_on_scale: bool,
    pub value: Option<String>,
}

pub fn parse_args(args: impl Iterator<Item = String>, valued: &str) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => options.smoke = true,
            "--reload-on-scale" => options.reload_on_scale = true,
            "--help" | "-h" => options.help = true,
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
    }

    #[test]
    fn arguments_are_checked() {
        let parse = |list: &[&str]| parse_args(list.iter().map(|s| (*s).to_owned()), "--output");
        assert_eq!(
            parse(&["--smoke", "--output", "DP-1"]).unwrap(),
            Options {
                smoke: true,
                help: false,
                reload_on_scale: false,
                value: Some("DP-1".to_owned())
            }
        );
        assert!(parse(&["--output"]).is_err());
        assert!(parse(&["--bogus"]).is_err());
    }
}
