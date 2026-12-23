//! JavaScript: what it cannot use in Glint, and what it imports.

use super::{Report, resolve, style::Motion};

/// Globals that a theme page does not have or may not use, with what to do.
const FORBIDDEN: &[(&str, &str)] = &[
    ("eval", "it does not run in Glint; write the code out"),
    (
        "fetch",
        "a theme has no network; ask Glint through @glint/sdk",
    ),
    (
        "XMLHttpRequest",
        "a theme has no network; ask Glint through @glint/sdk",
    ),
    (
        "WebSocket",
        "a theme has no network; ask Glint through @glint/sdk",
    ),
    (
        "EventSource",
        "a theme has no network; ask Glint through @glint/sdk",
    ),
    (
        "WebTransport",
        "a theme has no network; ask Glint through @glint/sdk",
    ),
    ("RTCPeerConnection", "a theme has no network"),
    ("importScripts", "there are no workers in Glint"),
    ("Worker", "there are no workers in Glint"),
    ("SharedWorker", "there are no workers in Glint"),
    (
        "localStorage",
        "it is not kept; use theme.storage of @glint/sdk",
    ),
    (
        "sessionStorage",
        "it is not kept; use theme.storage of @glint/sdk",
    ),
    (
        "indexedDB",
        "it is not kept; use theme.storage of @glint/sdk",
    ),
    (
        "require",
        "there is no Node.js in a theme; import a file and build",
    ),
];

/// Members, whatever they are called on.
const FORBIDDEN_MEMBERS: &[(&str, &str)] = &[
    ("sendBeacon", "a theme has no network"),
    ("serviceWorker", "there are no workers in Glint"),
    (
        "getUserMedia",
        "a theme cannot use the camera or the microphone",
    ),
    ("geolocation", "a theme cannot ask where the computer is"),
];

/// `text` with strings, comments and regular expressions blanked out, byte for
/// byte, so that every offset stays.
pub(super) fn code_only(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut at = 0;
    // The brace depth at which each open `${` of a template ends.
    let mut templates: Vec<usize> = Vec::new();
    let mut depth = 0_usize;
    let mut last = b';';
    let blank = |out: &mut [u8], from: usize, to: usize| {
        for byte in &mut out[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    while at < bytes.len() {
        let byte = bytes[at];
        let start = at;
        // After a value a slash divides; anywhere else it starts a pattern.
        let pattern = byte == b'/'
            && (!(matches!(last, b')' | b']' | b'}') || is_word(last))
                || ends_with_keyword(&out[..at]));
        match byte {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = text[at..].find('\n').map_or(bytes.len(), |end| at + end);
                blank(&mut out, start, at);
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = text[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| at + end + 4);
                blank(&mut out, start, at);
                continue;
            }
            b'"' | b'\'' => {
                at = string_end(bytes, at + 1, byte);
                blank(&mut out, start + 1, at.saturating_sub(1).max(start + 1));
            }
            b'`' => {
                at = template_end(bytes, at + 1, &mut templates, depth);
                blank(&mut out, start + 1, at.saturating_sub(1).max(start + 1));
            }
            b'/' if pattern => {
                at = regex_end(bytes, at + 1);
                blank(&mut out, start + 1, at);
            }
            b'{' => {
                depth += 1;
                at += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                at += 1;
                if templates.last() == Some(&depth) {
                    templates.pop();
                    at = template_end(bytes, at, &mut templates, depth);
                    blank(&mut out, start + 1, at.saturating_sub(1).max(start + 1));
                }
            }
            _ => at += 1,
        }
        if !byte.is_ascii_whitespace() {
            last = byte;
        }
    }
    // Every byte of a longer character was blanked or none was.
    String::from_utf8(out).unwrap_or_default()
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii()
}

fn ends_with_keyword(before: &[u8]) -> bool {
    let end = before.trim_ascii_end();
    ["return", "typeof", "case", "in", "of", "void", "delete"]
        .iter()
        .any(|word| {
            end.ends_with(word.as_bytes())
                && !end[..end.len() - word.len()]
                    .last()
                    .is_some_and(|byte| is_word(*byte))
        })
}

fn string_end(bytes: &[u8], mut at: usize, quote: u8) -> usize {
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            byte if *byte == quote || *byte == b'\n' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The end of a template's text: after the closing backtick, or after `${`.
fn template_end(bytes: &[u8], mut at: usize, open: &mut Vec<usize>, depth: usize) -> usize {
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'`' => return at + 1,
            b'$' if bytes.get(at + 1) == Some(&b'{') => {
                open.push(depth);
                // The brace is counted by the caller.
                return at + 1;
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

fn regex_end(bytes: &[u8], mut at: usize) -> usize {
    let mut class = false;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 1,
            b'[' => class = true,
            b']' => class = false,
            b'\n' => return at,
            b'/' if !class => return at + 1,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// Where `name` stands as a whole word.
fn words<'c>(code: &'c str, name: &'c str) -> impl Iterator<Item = usize> + 'c {
    code.match_indices(name)
        .map(|(at, _)| at)
        .filter(move |at| {
            let bytes = code.as_bytes();
            !at.checked_sub(1)
                .is_some_and(|before| is_word(bytes[before]))
                && !bytes
                    .get(at + name.len())
                    .is_some_and(|after| is_word(*after))
        })
}

/// Whether the word at `at` is the global of that name: not a member of something
/// else, not a key and not a declaration.
fn is_global(code: &str, at: usize, name: &str) -> bool {
    let before = code[..at].trim_end();
    let owner = before.strip_suffix('.').map(|owner| {
        let owner = owner.strip_suffix('?').unwrap_or(owner);
        ["window", "globalThis", "self"]
            .iter()
            .any(|global| owner.ends_with(global))
    });
    let after = code[at + name.len()..].trim_start();
    let key = after.starts_with(':') && before.ends_with(['{', ',']);
    // `{ fetch() {} }` and `class { fetch() {} }` declare a method.
    let method = after.starts_with('(') && {
        let mut depth = 0_usize;
        let end = after.find(|c| {
            depth = match c {
                '(' => depth + 1,
                ')' => depth - 1,
                _ => depth,
            };
            depth == 0
        });
        end.is_some_and(|end| after[end + 1..].trim_start().starts_with('{'))
    };
    let declared = ["function", "const", "let", "var", "class", "import"]
        .iter()
        .any(|word| before.ends_with(word));
    owner.unwrap_or(true) && !key && !method && !declared
}

pub(super) fn lint(report: &mut Report<'_>, package: Option<&[&str]>) {
    let text = report.text;
    let code = code_only(text);
    for (name, advice) in FORBIDDEN {
        let found = words(&code, name).find(|at| {
            let after = code[at + name.len()..].trim_start();
            // `Worker` or `require` alone may be the theme's own name.
            let used = after.starts_with('(') || (name.contains("Storage") || *name == "indexedDB");
            used && is_global(&code, *at, name)
        });
        if let Some(at) = found {
            report.error(
                "GLINT_LINT_FORBIDDEN_API",
                at,
                format!("`{name}`: {advice}"),
            );
        }
    }
    if let Some(at) = words(&code, "Function").find(|at| {
        code[..*at].trim_end().ends_with("new") && code[at + 8..].trim_start().starts_with('(')
    }) {
        report.error(
            "GLINT_LINT_FORBIDDEN_API",
            at,
            "`new Function`: it does not run in Glint; write the code out",
        );
    }
    for (name, advice) in FORBIDDEN_MEMBERS {
        if let Some(at) = words(&code, name).find(|at| code[..*at].trim_end().ends_with('.')) {
            report.error(
                "GLINT_LINT_FORBIDDEN_API",
                at,
                format!("`{name}`: {advice}"),
            );
        }
    }
    if let Some(at) = words(&code, "open").find(|at| {
        let before = code[..*at].trim_end();
        before.ends_with("window.") && code[at + 4..].trim_start().starts_with('(')
    }) {
        report.error(
            "GLINT_LINT_FORBIDDEN_API",
            at,
            "`window.open`: a theme opens only surfaces, with surfaces.toggle of @glint/sdk",
        );
    }
    let Some(package) = package else { return };
    for (at, specifier) in imports(text, &code) {
        if let Some(path) = specifier
            .starts_with(['.', '/'])
            .then(|| resolve(report.file, specifier))
            .flatten()
        {
            if !package.contains(&path.as_str()) {
                report.error(
                    "GLINT_LINT_MISSING_FILE",
                    at,
                    format!("{specifier} is not in the theme"),
                );
            }
        } else if !specifier.contains(':') {
            report.error(
                "GLINT_LINT_NOT_BUILT",
                at,
                format!("{specifier} is a package and not a file; run `glint theme build`"),
            );
        }
    }
}

/// The modules a script names: `from "x"`, `import "x"` and `import("x")`.
fn imports<'t>(text: &'t str, code: &str) -> Vec<(usize, &'t str)> {
    let mut found = Vec::new();
    for word in ["from", "import"] {
        for at in words(code, word) {
            if code[..at].trim_end().ends_with('.') {
                continue;
            }
            let after = &code[at + word.len()..];
            let mut rest = after.trim_start();
            if word == "import" {
                rest = rest.strip_prefix('(').map_or(rest, str::trim_start);
            }
            let Some(quote @ ('"' | '\'')) = rest.chars().next() else {
                continue;
            };
            let start = code.len() - rest.len() + 1;
            let end = text[start..]
                .find(quote)
                .map_or(text.len(), |length| start + length);
            found.push((start, &text[start..end]));
        }
    }
    found.sort_unstable();
    found
}

/// A script can move things as well, and can ask whether it should.
pub(super) fn motion(report: &Report<'_>, motion: &mut Motion) {
    if report.text.contains("prefers-reduced-motion") || report.text.contains("reducedMotion") {
        motion.respected = true;
    }
    let code = code_only(report.text);
    if motion.first.is_none()
        && let Some(at) = words(&code, "animate").find(|at| {
            code[..*at].trim_end().ends_with('.') && code[at + 7..].trim_start().starts_with('(')
        })
    {
        motion.note(report, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_comments_and_patterns_are_not_code() {
        for (text, code) in [
            (r#"a("eval(1)")"#, r#"a("       ")"#),
            ("a // eval(1)\nb", "a           \nb"),
            ("a/*eval*/b", "a        b"),
            (r#"x=/["'eval(]/g;y"#, "x=/          g;y"),
            ("a/b/eval", "a/b/eval"),
            ("return/eval(/.test(a)", "return/      .test(a)"),
            ("`eval ${b} eval`+c", "`     $ b      `+c"),
            ("`${`${a}`}`;b", "`$ `$ a ` `;b"),
        ] {
            let blanked = code_only(text);
            assert_eq!(blanked.len(), text.len(), "{text}");
            let visible = |text: &str| text.replace([' ', '{', '}', '$'], "");
            assert_eq!(visible(&blanked), visible(code), "{text}");
        }
        assert!(!code_only("`${a}` + 'ü eval' + /ü/").contains("eval"));
    }
}
