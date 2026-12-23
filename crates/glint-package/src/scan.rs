//! Heuristic static content restrictions for UI files and static assets.
//!
//! Two scans, both defence in depth only:
//!
//! - [`find_remote_reference`]: HTML, SVG, CSS and JavaScript must not load
//!   anything from the network or a share (`GLINT_PACKAGE_REMOTE_REFERENCE`).
//! - [`find_active_content`]: SVG files are images, i.e. inert data, and must
//!   not carry scripts, `foreignObject`, event handlers, `javascript:` URLs or
//!   XML entity declarations (`GLINT_PACKAGE_ACTIVE_CONTENT`).
//!
//! The real control is the renderer's Content Security Policy (RND epic): a
//! scanner cannot see `eval`, string-built URLs or `fetch(variable)`. The
//! scans exist so obviously networked or scripted packages fail at import
//! with a clear message instead of failing silently offline.
//!
//! What a browser reads the same is compared the same: matching is ASCII
//! case-insensitive, attribute quotes are honoured (a `>` inside one does not
//! end the tag), character references and CSS escapes are decoded, and URLs
//! are normalized as the URL standard does before their scheme is compared.
//!
//! Every `<` is tried as the start of a tag, also inside comments, scripts
//! and other attributes. A scanner that disagreed with the browser about
//! where those end could be made to skip a real tag; this one cannot.
//!
//! Started from the SPK-007 spike (`spikes/package-security`); PKG-004 added
//! more attribute separators, loading attributes and network APIs, the SVG
//! scan, and the tokenizer.

use std::collections::HashSet;

/// URL prefixes that reach the network or a share, after [`url_prefix`].
const REMOTE_PREFIXES: &[&str] = &[
    "http:", "https:", "//", "ftp:", "ftps:", "sftp:", "smb:", "ws:", "wss:", "file:",
];

/// Attributes that load content, on any element but `<a>`. A namespace prefix
/// (`xlink:href`) is ignored.
const LOADING_ATTRIBUTES: &[&str] = &[
    "src",
    "href",
    "data",
    "action",
    "poster",
    "formaction",
    "background",
    "manifest",
    "codebase",
    "archive",
    "ping",
    "base",
    "srcset",
    "imagesrcset",
];

/// The first characters of `value` that decide where a URL points. Like the
/// URL standard, tabs and line breaks are dropped wherever they are, leading
/// spaces and control characters are ignored and `\` reads as `/`. Leading
/// quotes are ignored too, for values taken from CSS.
fn url_prefix(value: &str) -> String {
    const LONGEST: usize = "javascript:".len();
    value
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .skip_while(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\''))
        .take(LONGEST)
        .map(|c| {
            if c == '\\' {
                '/'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

/// True for values that would make the renderer reach the network or a share.
fn is_remote(value: &str) -> bool {
    let start = url_prefix(value);
    REMOTE_PREFIXES
        .iter()
        .any(|prefix| start.starts_with(prefix))
}

/// Return the first remote reference found in a scanned text file.
pub fn find_remote_reference(name: &str, bytes: &[u8]) -> Option<String> {
    // A byte order mark overrides every other encoding declaration, and the
    // scans below read UTF-8.
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        return Some("UTF-16 text, which cannot be checked".to_owned());
    }
    let text = String::from_utf8_lossy(bytes);
    let lower = text.to_ascii_lowercase();
    match extension(name).as_str() {
        "html" | "htm" | "xhtml" | "svg" => scan_document(&lower, &mut Budget::for_text(&lower)),
        "css" => scan_css(&lower, &mut Budget::for_text(&lower)),
        "js" | "mjs" | "cjs" => scan_js(&lower, &mut Budget::for_text(&lower)),
        _ => None,
    }
}

/// Return the first active construct in a file that must be inert data.
/// Only SVG images are checked; HTML entrypoints are sandboxed UI governed by
/// the renderer CSP.
pub fn find_active_content(name: &str, bytes: &[u8]) -> Option<String> {
    if extension(name) != "svg" {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let lower = text.to_ascii_lowercase();
    // Entity declarations enable billion-laughs expansion and external
    // entities; an SVG image never needs them.
    if lower.contains("<!entity") {
        return Some("<!ENTITY".to_owned());
    }
    if lower.contains("javascript:") {
        return Some("javascript:".to_owned());
    }
    visit_tags(
        &lower,
        &mut Budget::for_text(&lower),
        &mut |_, element, attribute| match attribute {
            None => matches!(
                element.local,
                "script" | "foreignobject" | "handler" | "listener"
            )
            .then(|| format!("<{}", element.name)),
            Some((name, value)) => {
                let event = name.strip_prefix("on").unwrap_or("");
                if event.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                    Some(name.to_owned())
                } else if url_prefix(&decode_references(value)).starts_with("javascript:") {
                    Some("javascript:".to_owned())
                } else {
                    None
                }
            }
        },
    )
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// `svg:script` and other prefixed names, without the prefix.
fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Documents in `srcdoc` attributes that may be nested in each other.
const MAX_NESTED_DOCUMENTS: usize = 4;

/// What scanning one file may still cost. Every pass over its markup, styles
/// and scripts shares it, and so do the documents nested in it, so neither
/// repetition nor nesting can multiply the work.
struct Budget {
    bytes: usize,
    nested: usize,
}

impl Budget {
    fn for_text(text: &str) -> Self {
        Self {
            bytes: text.len().saturating_mul(32),
            nested: 0,
        }
    }

    /// Account for reading `bytes` more; the finding when that is too many.
    fn read(&mut self, bytes: usize) -> Option<String> {
        match self.bytes.checked_sub(bytes) {
            Some(left) => {
                self.bytes = left;
                None
            }
            None => Some("text too tangled to check".to_owned()),
        }
    }
}

/// A tag name as written and without its prefix. Split once per tag: a name can
/// be as long as the file.
#[derive(Clone, Copy)]
struct Element<'a> {
    name: &'a str,
    local: &'a str,
}

/// Judges a tag name with one of its attributes, or with none.
type TagCheck<'a> =
    dyn FnMut(&mut Budget, Element<'_>, Option<(&str, &str)>) -> Option<String> + 'a;

/// Call `check` for every tag in lowercase `text` (with no attribute) and for
/// each of its attributes, as `(name, raw value)`; stop at the first finding.
///
/// Tags are split like the HTML tokenizer does. Every `<` starts one, so tags
/// overlap; a tail that was already checked for the same kind of element is
/// not read again, and a file that would still take disproportionate work is
/// reported instead of being passed unchecked.
fn visit_tags(text: &str, budget: &mut Budget, check: &mut TagCheck<'_>) -> Option<String> {
    let bytes = text.as_bytes();
    let until = |from: usize, stop: &dyn Fn(u8) -> bool| {
        bytes[from..]
            .iter()
            .position(|b| stop(*b))
            .map_or(bytes.len(), |offset| from + offset)
    };
    let space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c);
    let mut checked = HashSet::new();
    for (start, _) in text.match_indices('<') {
        // Closing tags and comments load nothing.
        if matches!(bytes.get(start + 1), None | Some(b'/' | b'!')) {
            continue;
        }
        let mut at = until(start + 1, &|b| space(b) || matches!(b, b'/' | b'>'));
        let name = &text[start + 1..at];
        let element = Element {
            name,
            local: local_name(name),
        };
        if let Some(found) = budget
            .read(at - start)
            .or_else(|| check(budget, element, None))
        {
            return Some(found);
        }
        // What an attribute means depends on these two elements only.
        let kind = match element.local {
            "a" => 1u8,
            "meta" => 2,
            _ => 0,
        };
        loop {
            let name_start = until(at, &|b| !space(b) && b != b'/');
            if let Some(found) = budget.read(name_start - at) {
                return Some(found);
            }
            if name_start == bytes.len()
                || bytes[name_start] == b'>'
                || !checked.insert((name_start, kind))
            {
                break;
            }
            // An `=` here belongs to the name.
            let name_end = until(name_start + 1, &|b| {
                space(b) || matches!(b, b'/' | b'>' | b'=')
            });
            at = until(name_end, &|b| !space(b));
            let mut value = "";
            if bytes.get(at) == Some(&b'=') {
                at = until(at + 1, &|b| !space(b));
                match bytes.get(at) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        let end = until(at + 1, &|b| b == quote);
                        value = &text[at + 1..end];
                        at = bytes.len().min(end + 1);
                    }
                    _ => {
                        let end = until(at, &|b| space(b) || b == b'>');
                        value = &text[at..end];
                        at = end;
                    }
                }
            }
            let attribute = Some((&text[name_start..name_end], value));
            if let Some(found) = budget
                .read(at - name_start)
                .or_else(|| check(budget, element, attribute))
            {
                return Some(found);
            }
        }
    }
    None
}

/// Decode the character references that can spell a URL or a tag: numeric
/// ones and the names of the punctuation involved. `value` is lowercase, so
/// names match without case.
fn decode_references(value: &str) -> String {
    const NAMED: &[(&str, char)] = &[
        ("tab", '\t'),
        ("newline", '\n'),
        ("colon", ':'),
        ("sol", '/'),
        ("bsol", '\\'),
        ("lt", '<'),
        ("gt", '>'),
        ("quot", '"'),
        ("apos", '\''),
        ("equals", '='),
        ("lpar", '('),
        ("rpar", ')'),
        ("comma", ','),
        ("period", '.'),
        ("amp", '&'),
    ];
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let decoded = if let Some(number) = rest.strip_prefix('#') {
            let (digits, radix) = match number.strip_prefix('x') {
                Some(hex) => (hex, 16),
                None => (number, 10),
            };
            let len = digits
                .find(|c: char| !c.is_digit(radix))
                .unwrap_or(digits.len());
            let code = u32::from_str_radix(&digits[..len], radix).ok();
            (len > 0).then(|| {
                let c = code.and_then(char::from_u32).unwrap_or('\u{fffd}');
                (c.to_ascii_lowercase(), &digits[len..])
            })
        } else {
            NAMED
                .iter()
                .find_map(|(name, c)| Some((*c, rest.strip_prefix(name)?)))
        };
        match decoded {
            Some((c, tail)) => {
                out.push(c);
                rest = tail.strip_prefix(';').unwrap_or(tail);
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// Markup with the CSS and JavaScript it may embed.
fn scan_document(lower: &str, budget: &mut Budget) -> Option<String> {
    scan_markup(lower, budget)
        .or_else(|| scan_css(lower, budget))
        .or_else(|| scan_js(lower, budget))
}

/// The document in a `srcdoc` attribute.
fn scan_nested_document(lower: &str, budget: &mut Budget) -> Option<String> {
    if budget.nested == MAX_NESTED_DOCUMENTS {
        return Some("documents nested too deeply to check".to_owned());
    }
    budget.nested += 1;
    let found = budget
        .read(lower.len())
        .or_else(|| scan_document(lower, budget));
    budget.nested -= 1;
    found
}

fn scan_markup(lower: &str, budget: &mut Budget) -> Option<String> {
    visit_tags(lower, budget, &mut |budget, element, attribute| {
        let (name, value) = attribute?;
        let name = local_name(name);
        let decoded = decode_references(value);
        match name {
            // A whole document, and a declaration list.
            "srcdoc" => scan_nested_document(&decoded, budget),
            "style" => scan_css(&decoded, budget),
            // <meta http-equiv="refresh" content="0;url=https://...">
            "content" if element.local == "meta" => {
                refresh_target(&decoded).filter(|url| is_remote(url))
            }
            // An `<a href>` is navigation, not a dependency, but `<a ping>`
            // sends a request when the link is followed.
            _ if element.local == "a" && name != "ping" => None,
            // Lists of URLs.
            "srcset" | "imagesrcset" | "ping" | "archive" => decoded
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .any(is_remote)
                .then_some(decoded),
            _ if LOADING_ATTRIBUTES.contains(&name) && is_remote(&decoded) => Some(decoded),
            _ => None,
        }
    })
}

/// The URL of a `<meta http-equiv="refresh">` value such as `0; url='x'`.
/// `None` for any other `content`, which never starts with a number and a
/// separator followed by a URL.
fn refresh_target(content: &str) -> Option<String> {
    let after = content
        .trim_start()
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if after.len() == content.trim_start().len() {
        return None;
    }
    let target = after.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ';' | ','));
    let url = target
        .strip_prefix("url")
        .and_then(|rest| rest.trim_start().strip_prefix('='));
    Some(url.unwrap_or(target).to_owned())
}

/// Scan CSS as written, with escapes decoded, and with comments removed too.
/// Each reading can hide a reference from the others: a comment may split
/// `@import/**/"..."`, and a string may contain `/*`.
fn scan_css(lower: &str, budget: &mut Budget) -> Option<String> {
    scan_css_text(lower, budget)
        .or_else(|| scan_css_text(&decode_css_escapes(lower), budget))
        .or_else(|| {
            let bare = without_comments(lower);
            scan_css_text(&bare, budget)
                .or_else(|| scan_css_text(&decode_css_escapes(&bare), budget))
        })
}

/// `\68 ttps:` and `\h` (with a one-character non-hex escape) as the CSS
/// tokenizer reads them; an escaped line break disappears.
fn decode_css_escapes(lower: &str) -> String {
    let mut out = String::with_capacity(lower.len());
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = 0u32;
        let mut digits = 0;
        while digits < 6
            && let Some(digit) = chars.peek().and_then(|c| c.to_digit(16))
        {
            code = code * 16 + digit;
            digits += 1;
            chars.next();
        }
        if digits > 0 {
            chars.next_if(char::is_ascii_whitespace);
            let c = char::from_u32(code).unwrap_or('\u{fffd}');
            out.push(c.to_ascii_lowercase());
        } else if let Some(c) = chars.next()
            && c != '\n'
        {
            out.push(c);
        }
    }
    out
}

/// Replace every `/* ... */` with a space.
fn without_comments(lower: &str) -> String {
    let mut out = String::with_capacity(lower.len());
    let mut rest = lower;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        out.push(' ');
        rest = rest[start + 2..]
            .split_once("*/")
            .map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    out
}

fn scan_css_text(lower: &str, budget: &mut Budget) -> Option<String> {
    if let Some(found) = budget.read(lower.len()) {
        return Some(found);
    }
    for marker in ["url(", "@import"] {
        let mut rest = lower;
        while let Some(pos) = rest.find(marker) {
            rest = &rest[pos + marker.len()..];
            // `@import url(`; a further `url(` is a marker of its own.
            let candidate = rest.trim_start();
            let candidate = candidate.strip_prefix("url(").unwrap_or(candidate);
            if is_remote(candidate) {
                let end = candidate.find([')', ';', '\n']).unwrap_or(candidate.len());
                return Some(candidate[..end].trim().to_owned());
            }
        }
    }
    // image-set("https://..." 1x): bare strings load images too.
    let mut rest = lower;
    while let Some(pos) = rest.find("image-set(") {
        rest = &rest[pos + "image-set(".len()..];
        let mut depth = 1u32;
        let end = rest
            .find(|c| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth == 0 || matches!(c, ';' | '}')
            })
            .unwrap_or(rest.len());
        // Every marker is tried, also one inside another, so the parts between
        // them may be read again. They are read more slowly than the rest.
        if let Some(found) = budget.read(end.saturating_mul(4)) {
            return Some(found);
        }
        for (index, part) in rest[..end].split(['"', '\'']).enumerate() {
            if index % 2 == 1 && is_remote(part) {
                return Some(part.to_owned());
            }
        }
    }
    None
}

/// Scan JavaScript as written and with block comments removed
/// (`import/**/("https://...")`).
fn scan_js(lower: &str, budget: &mut Budget) -> Option<String> {
    scan_js_text(lower, budget).or_else(|| scan_js_text(&without_comments(lower), budget))
}

/// `text` after the spaces and comments it starts with.
fn skip_js_space(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        let after = if let Some(comment) = rest.strip_prefix("/*") {
            comment.split_once("*/").map_or("", |(_, tail)| tail)
        } else if let Some(comment) = rest.strip_prefix("//") {
            comment.split_once('\n').map_or("", |(_, tail)| tail)
        } else {
            return rest;
        };
        rest = after.trim_start();
    }
}

fn scan_js_text(lower: &str, budget: &mut Budget) -> Option<String> {
    if let Some(found) = budget.read(lower.len()) {
        return Some(found);
    }
    for marker in [
        "import(",
        "from",
        "import",
        "importscripts(",
        "new worker(",
        "new sharedworker(",
        "new websocket(",
        "new eventsource(",
        "sendbeacon(",
        "fetch(",
    ] {
        let mut rest = lower;
        while let Some(pos) = rest.find(marker) {
            rest = &rest[pos + marker.len()..];
            let candidate = skip_js_space(rest);
            let candidate = candidate.strip_prefix('(').map_or(candidate, skip_js_space);
            // The same comment may follow several markers.
            if let Some(found) = budget.read(rest.len() - candidate.len()) {
                return Some(found);
            }
            let Some(quote @ ('"' | '\'' | '`')) = candidate.chars().next() else {
                continue;
            };
            let value = candidate[1..].split(quote).next().unwrap_or("");
            if let Some(found) = budget.read(value.len()) {
                return Some(found);
            }
            if is_remote(value) {
                return Some(value.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(name: &str, text: &str) -> Option<String> {
        find_remote_reference(name, text.as_bytes())
    }

    fn active(text: &str) -> Option<String> {
        find_active_content("assets/x.svg", text.as_bytes())
    }

    #[test]
    fn slash_and_quote_separate_attributes() {
        assert!(remote("i.html", "<script/src=\"https://x.example/a.js\">").is_some());
        assert!(remote("i.html", "<img alt=\"x\"src=\"https://x.example/a.png\">").is_some());
        assert!(remote("i.html", "<img datasrc=\"https://x.example\">").is_none());
    }

    #[test]
    fn anchor_href_is_navigation_but_ping_is_a_request() {
        assert!(remote("i.html", "<a href=\"https://example.org\">x</a>").is_none());
        assert!(remote("i.html", "<a href=\"#\" ping=\"https://t.example\">x</a>").is_some());
    }

    #[test]
    fn more_loading_attributes_and_apis_are_seen() {
        assert!(remote("i.html", "<body background=\"http://x.example/b.png\">").is_some());
        assert!(
            remote(
                "i.html",
                "<link imagesrcset=\"a.png 1x, https://x/b.png 2x\">"
            )
            .is_some()
        );
        assert!(
            remote(
                "s.css",
                "a { background: image-set(\"https://x/a.png\" 1x); }"
            )
            .is_some()
        );
        assert!(remote("s.css", "a { background: image-set(\"a.png\" 1x); }").is_none());
        assert!(remote("m.js", "new WebSocket('wss://x.example/s')").is_some());
        assert!(remote("m.js", "navigator.sendBeacon(\"https://t.example\", d)").is_some());
        assert!(remote("m.js", "new EventSource(`https://x.example/e`)").is_some());
    }

    #[test]
    fn local_and_data_references_are_allowed() {
        assert!(
            remote(
                "i.html",
                "<script type=\"module\" src=\"./main.js\"></script>"
            )
            .is_none()
        );
        assert!(
            remote(
                "s.css",
                "a { background: url(data:image/png;base64,AAAA); }"
            )
            .is_none()
        );
        assert!(remote("m.js", "const a = Array.from('abc');").is_none());
    }

    #[test]
    fn svg_active_content_is_found() {
        assert_eq!(
            active("<svg><script>alert(1)</script></svg>").as_deref(),
            Some("<script")
        );
        assert_eq!(
            active("<svg><SVG:Script/></svg>").as_deref(),
            Some("<svg:script")
        );
        assert_eq!(
            active("<svg><foreignObject><div/></foreignObject></svg>").as_deref(),
            Some("<foreignobject")
        );
        assert_eq!(active("<svg onload=\"x()\"/>").as_deref(), Some("onload"));
        assert_eq!(
            active("<svg><rect/onclick='x()'/></svg>").as_deref(),
            Some("onclick")
        );
        assert_eq!(
            active("<svg><a href=\"javascript:x()\"/></svg>").as_deref(),
            Some("javascript:")
        );
        assert_eq!(
            active("<!DOCTYPE svg [<!ENTITY a \"aaaa\">]><svg>&a;</svg>").as_deref(),
            Some("<!ENTITY")
        );
    }

    #[test]
    fn inert_svg_passes() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" role="img" aria-labelledby="t">
            <title id="t">Preview</title><rect width="10" height="10" fill="#000" font="mono"/>
            <text x="1" y="2" content="one two">Done</text></svg>"##;
        assert_eq!(active(svg), None);
        assert_eq!(find_active_content("i.html", b"<script></script>"), None);
    }

    #[test]
    fn a_quoted_bracket_does_not_end_the_tag() {
        for text in [
            "<script data-when=\"a>b\" src=\"https://x.example/a.js\"></script>",
            "<link title='x>y' rel=\"stylesheet\" href=\"https://x.example/a.css\">",
            "<script title=\" src='./x' \" src=\"https://x.example/a.js\">",
            "<img alt=\"'>\" src='https://x.example/a.png'>",
            "<img alt= '\">' src=https://x.example/a.png>",
        ] {
            assert!(remote("i.html", text).is_some(), "{text}");
        }
        assert_eq!(
            active("<svg><g data=\"a>b\" onload=\"x()\"/></svg>").as_deref(),
            Some("onload")
        );
        assert!(remote("i.html", "<p title=\"a>b\">src=\"./x\"</p>").is_none());
    }

    /// Text that makes a tokenizer lose its place must not hide what follows.
    #[test]
    fn unbalanced_quotes_and_comments_hide_nothing() {
        for before in [
            "<!-- <a title=\" -->",
            "<!--> <p title=\">",
            "<p title=\"",
            "<script>if (a <b) x = '</script>",
            "<title><a \"</title>",
            "<style>a::after{content:'<b title=\"'}</style>",
        ] {
            let text = format!("{before}<script src=\"https://x.example/a.js\"></script>");
            assert!(remote("i.html", &text).is_some(), "{text}");
        }
    }

    #[test]
    fn urls_are_normalized_before_they_are_compared() {
        for url in [
            "/\\x.example/a.js",
            "\\/x.example/a.js",
            "\\\\x.example\\a.js",
            "ht\ntps://x.example/a.js",
            "\thttps:x.example/a.js",
            "/\t/x.example/a.js",
            " \u{1}https://x.example/a.js",
            "&#104;ttps://x.example/a.js",
            "&#x68ttps&colon;//x.example/a.js",
            "https&#58//x.example/a.js",
            "&sol;&sol;x.example/a.js",
            "HTTPS&Tab;://x.example/a.js",
        ] {
            let text = format!("<script src=\"{url}\"></script>");
            assert!(remote("i.html", &text).is_some(), "{text:?}");
        }
        for url in [
            "/a.js",
            "./https:/a.js",
            "a.js?u=https://x",
            "&amp;#104;ttps:",
        ] {
            let text = format!("<script src=\"{url}\"></script>");
            assert!(remote("i.html", &text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn nested_documents_styles_and_refreshes_are_read() {
        for text in [
            "<iframe srcdoc=\"&lt;script src='https://x.example/a.js'&gt;\"></iframe>",
            "<p style=\"background:url(&#104;ttps://x.example/a.png)\">",
            "<meta http-equiv=refresh content=\"0; URL = 'https://x.example'\">",
            "<meta http-equiv=refresh content=\"0;https://x.example\">",
        ] {
            assert!(remote("i.html", text).is_some(), "{text}");
        }
        for text in [
            "<meta name=viewport content=\"width=device-width, initial-scale=1\">",
            "<meta property=\"og:url\" content=\"https://example.org\">",
            "<meta http-equiv=refresh content=\"5;url=./next.html\">",
        ] {
            assert!(remote("i.html", text).is_none(), "{text}");
        }
        let svg =
            "<svg xmlns:x=\"http://www.w3.org/1999/xlink\"><image x:href=\"https://x\"/></svg>";
        assert!(remote("a.svg", svg).is_some());
        assert_eq!(
            active("<svg><set to=\"java&#115;cript:x()\"/></svg>").as_deref(),
            Some("javascript:")
        );
    }

    #[test]
    fn css_comments_and_escapes_hide_nothing() {
        for text in [
            "@import/**/\"https://x.example/a.css\";",
            "@import /* a */ url( /* b */ 'https://x.example/a.css');",
            "@\\69mport '\\68 ttps://x.example/a.css';",
            "a{background:u\\72l(//x.example/a.png)}",
            "a{background:url(\"ht\\\ntps://x.example/a.png\")}",
            "a{content:\"/*\";background:url(https://x.example/a.png);content:\"*/\"}",
            "a{background:image-set(url(a.png) 1x, \"https://x.example/a.png\" 2x)}",
        ] {
            assert!(remote("s.css", text).is_some(), "{text}");
        }
        assert!(remote("s.css", "a{content:'\\201C';background:url(a.png)}").is_none());
        for text in [
            "import/**/\"https://x.example/a.js\"",
            "import/**/(/* a */\"https://x.example/a.js\")",
            "import // c\n\"https://x.example/a.js\"",
            "export * from // a\n /* b */ // c\n 'https://x.example/a.js'",
        ] {
            assert!(remote("m.js", text).is_some(), "{text}");
        }
        assert!(remote("m.js", "import // https://x.example\n './a.js'").is_none());
    }

    #[test]
    fn text_that_cannot_be_checked_is_reported() {
        let utf16: Vec<u8> = "\u{feff}<script src=\"https://x.example/a.js\">"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(find_remote_reference("i.html", &utf16).is_some());

        // Overlapping tags that share one endless attribute value: the answer
        // must come from the budget, not after quadratic work.
        for piece in ["<a/b=x", "<a b='\"", "<a", "<a \"", "<"] {
            let text = piece.repeat(4 * 1024 * 1024 / piece.len());
            let started = std::time::Instant::now();
            let _ = remote("i.html", &text);
            assert!(started.elapsed().as_secs() < 20, "{piece}");
        }
        assert!(remote("i.html", &"<a/b=x".repeat(100_000)).is_some());
        // One endless element name in front of many attributes.
        for attributes in ["*/", "new "] {
            let half = 2 * 1024 * 1024;
            let text = "<".repeat(half) + &attributes.repeat(half / attributes.len());
            for name in ["i.html", "i.svg"] {
                let started = std::time::Instant::now();
                let _ = remote(name, &text);
                let _ = find_active_content(name, text.as_bytes());
                assert!(started.elapsed().as_secs() < 20, "{attributes} in {name}");
            }
        }
        // Many tags in front of one endless run of spaces, and many markers in
        // front of one endless string.
        let limit = 4 * 1024 * 1024;
        let spaces = "<".repeat(11_000) + &" ".repeat(limit - 11_000);
        let string = "from//".repeat(4_000) + "\n'" + &"\u{1}".repeat(limit - 24_002);
        for (text, name) in [(&spaces, "i.html"), (&spaces, "i.svg"), (&string, "m.js")] {
            let started = std::time::Instant::now();
            let _ = remote(name, text);
            let _ = find_active_content(name, text.as_bytes());
            assert!(
                started.elapsed().as_secs() < 20,
                "one endless run in {name}"
            );
        }
        // The same with styles and scripts, alone and inside a document.
        for (piece, name) in [
            ("url(", "s.css"),
            ("@import url(", "s.css"),
            ("image-set(", "s.css"),
            ("image-set(\"", "s.css"),
            ("image-set('/*", "s.css"),
            ("import//", "m.js"),
            ("import/*", "m.js"),
            ("import\"from'", "m.js"),
        ] {
            let text = piece.repeat(4 * 1024 * 1024 / piece.len());
            for name in [name, "i.html"] {
                let started = std::time::Instant::now();
                let _ = remote(name, &text);
                assert!(started.elapsed().as_secs() < 20, "{piece} in {name}");
            }
        }
        assert!(remote("s.css", &"image-set(".repeat(100_000)).is_some());
        assert!(
            remote(
                "s.css",
                &format!("{}//x.example/a.png)", "url(".repeat(1000))
            )
            .is_some()
        );
        // The same with nested documents, which must not multiply the work.
        for piece in ["<a/srcdoc=", "<a/style=", "<a srcdoc='<a srcdoc=\""] {
            for count in [40, 100_000] {
                let started = std::time::Instant::now();
                let _ = remote("i.html", &piece.repeat(count));
                assert!(started.elapsed().as_secs() < 20, "{piece}");
            }
        }
        assert!(remote("i.html", &"<a/srcdoc=".repeat(40)).is_some());
        // Ordinary minified code stays well inside it.
        let script = format!(
            "<script>{}</script>",
            "if(a<b&&c>d){e=\"<i>\"}".repeat(50_000)
        );
        assert_eq!(remote("i.html", &script), None);
        // So does a sheet full of image sets.
        let sheet = "a{background:image-set(\"a.png\" 1x,url(b.png) 2x)}".repeat(50_000);
        assert_eq!(remote("s.css", &sheet), None);
        assert_eq!(remote("i.html", &format!("<style>{sheet}</style>")), None);
    }
}
