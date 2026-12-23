//! HTML pages and the elements in JSX.

use super::{Report, resolve};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    Html,
    Jsx,
}

/// A tag as it is written.
struct Tag<'t> {
    name: &'t str,
    /// Name in lower case, and the value: a text, an expression, or nothing.
    attributes: Vec<(String, Option<&'t str>)>,
    closing: bool,
    /// `<x />`.
    empty: bool,
    start: usize,
    end: usize,
}

impl Tag<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.unwrap_or_default())
    }

    fn is(&self, names: &[&str]) -> bool {
        names.contains(&self.name)
    }

    /// `{...props}`: anything may be in there.
    fn spreads(&self) -> bool {
        self.attributes.iter().any(|(name, _)| name == "...")
    }

    fn has_text(&self, name: &str) -> bool {
        self.get(name)
            .is_some_and(|value| !value.trim_matches(['{', '}', '"', '\'', ' ']).is_empty())
    }
}

const RAW: &[&str] = &["script", "style", "textarea", "title"];

/// Every tag of `text`. In JSX only lower-case names are elements; a component
/// has its own file.
fn tags(text: &str, dialect: Dialect) -> Vec<Tag<'_>> {
    let bytes = text.as_bytes();
    let mut tags: Vec<Tag<'_>> = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find('<') {
        let start = at + found;
        at = start + 1;
        if dialect == Dialect::Html && text[start..].starts_with("<!--") {
            at = text[start..]
                .find("-->")
                .map_or(text.len(), |end| start + end + 3);
            continue;
        }
        let closing = bytes.get(at) == Some(&b'/');
        let name_start = at + usize::from(closing);
        let name_end = text[name_start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .map_or(text.len(), |length| name_start + length);
        let name = &text[name_start..name_end];
        let element = name.starts_with(|c: char| {
            c.is_ascii_lowercase() || (dialect == Dialect::Html && c.is_ascii_uppercase())
        });
        // `a <b` in code: a tag name is followed by a space, a slash or the end.
        let ends = matches!(
            bytes.get(name_end),
            Some(b' ' | b'\n' | b'\t' | b'\r' | b'>' | b'/')
        );
        if !element || !ends {
            continue;
        }
        let (attributes, empty, end) = attributes(text, name_end);
        at = end;
        // The text of a script is not markup.
        if dialect == Dialect::Html && !closing && !empty && RAW.contains(&name) {
            let close = format!("</{name}");
            at = text[end..]
                .find(&close)
                .map_or(text.len(), |length| end + length);
        }
        tags.push(Tag {
            name,
            attributes,
            closing,
            empty,
            start,
            end,
        });
    }
    tags
}

type Attributes<'t> = Vec<(String, Option<&'t str>)>;

/// The attributes from `at` to the `>` that ends the tag: whether the tag is
/// empty, and where it ends.
fn attributes(text: &str, mut at: usize) -> (Attributes<'_>, bool, usize) {
    let bytes = text.as_bytes();
    let mut attributes = Vec::new();
    let mut empty = false;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'>' => return (attributes, empty, at + 1),
            b'/' => {
                empty = true;
                at += 1;
            }
            b'{' => {
                // A spread, or a comment.
                let end = braces(text, at);
                if text[at..end].contains("...") {
                    attributes.push(("...".to_owned(), None));
                }
                at = end;
            }
            byte if byte.is_ascii_whitespace() => at += 1,
            _ => {
                empty = false;
                let end = text[at..]
                    .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/' | '{'))
                    .map_or(text.len(), |length| at + length)
                    .max(at + 1);
                // A name can start with a character of more than one byte.
                let end = (end..=text.len())
                    .find(|end| text.is_char_boundary(*end))
                    .unwrap_or(text.len());
                let name = text[at..end].to_ascii_lowercase();
                at = end;
                let rest = text[at..].trim_start();
                let Some(value) = rest.strip_prefix('=') else {
                    attributes.push((name, None));
                    continue;
                };
                at = text.len() - value.trim_start().len();
                let (from, to, next) = value_at(text, at);
                attributes.push((name, Some(&text[from..to])));
                at = next;
            }
        }
    }
    (attributes, empty, text.len())
}

/// Where the value that starts at `at` begins and ends, and what follows it.
fn value_at(text: &str, at: usize) -> (usize, usize, usize) {
    match text.as_bytes().get(at) {
        Some(quote @ (b'"' | b'\'')) => {
            let end = text[at + 1..]
                .find(char::from(*quote))
                .map_or(text.len(), |length| at + 1 + length);
            (at + 1, end, (end + 1).min(text.len()))
        }
        Some(b'{') => {
            let end = braces(text, at);
            (at, end, end)
        }
        _ => {
            let end = text[at..]
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .map_or(text.len(), |length| at + length);
            (at, end, end)
        }
    }
}

/// The end of the `{…}` that starts at `at`.
fn braces(text: &str, at: usize) -> usize {
    let mut depth = 0_usize;
    for (offset, c) in text[at..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + offset + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Whether people who use a screen reader get a name for the element at `index`:
/// from an attribute, its text, or a picture with one.
fn is_named(text: &str, tags: &[Tag<'_>], index: usize) -> bool {
    let tag = &tags[index];
    if tag.spreads()
        || ["aria-label", "aria-labelledby", "title"]
            .iter()
            .any(|name| tag.has_text(name))
    {
        return true;
    }
    if tag.empty {
        return false;
    }
    let mut from = tag.end;
    let mut depth = 0_usize;
    let mut hidden = 0_usize;
    for inner in &tags[index + 1..] {
        let visible = text[from..inner.start.max(from)].trim();
        if hidden == 0 && !visible.is_empty() {
            return true;
        }
        from = inner.end;
        if inner.closing {
            if inner.name == tag.name && depth == 0 {
                return false;
            }
            depth = depth.saturating_sub(1);
            hidden = hidden.saturating_sub(usize::from(hidden > 0));
            continue;
        }
        let void = inner.empty || inner.is(&["img", "input", "br", "hr", "wbr", "path", "circle"]);
        let invisible = hidden > 0 || inner.get("aria-hidden").is_some_and(|v| v.contains("true"));
        if !invisible
            && (inner.has_text("alt")
                || inner.has_text("aria-label")
                || inner.is(&["title"])
                || inner.spreads())
        {
            return true;
        }
        if !void {
            depth += 1;
            hidden += usize::from(invisible);
        }
    }
    // A component of the theme, or the rest of an expression: not decided here.
    !text[from.min(text.len())..].trim().is_empty()
}

/// What can be checked of each element, in HTML and in JSX.
pub(super) fn elements(report: &mut Report<'_>, dialect: Dialect) {
    let text = report.text;
    let tags = tags(text, dialect);
    for (index, tag) in tags.iter().enumerate() {
        if tag.closing {
            continue;
        }
        let at = tag.start;
        let name = tag.name.to_ascii_lowercase();
        let hidden = tag.get("aria-hidden").is_some_and(|v| v.contains("true"))
            || tag.get("type") == Some("hidden");
        if hidden {
            continue;
        }
        match name.as_str() {
            "img" if tag.get("alt").is_none() && !tag.spreads() => report.warn(
                "GLINT_A11Y_LABEL",
                at,
                "this image has no `alt`; describe it, or write `alt=\"\"` when it is decoration",
            ),
            "input" | "select" | "textarea" => {
                let labelled = tag.get("id").is_some_and(|id| {
                    tags.iter()
                        .any(|label| [label.get("for"), label.get("htmlfor")].contains(&Some(id)))
                }) || in_label(&tags[..index]);
                let named = ["aria-label", "aria-labelledby", "title"]
                    .iter()
                    .any(|name| tag.has_text(name));
                let button = matches!(tag.get("type"), Some("submit" | "reset" | "button"))
                    && tag.has_text("value");
                if !(labelled || named || button || tag.spreads()) {
                    report.warn(
                        "GLINT_A11Y_LABEL",
                        at,
                        format!("this <{name}> has no label; add `aria-label` or a <label>"),
                    );
                }
            }
            "button" | "a" if !is_named(text, &tags, index) => {
                if name == "button" || tag.get("href").is_some() {
                    report.warn(
                        "GLINT_A11Y_LABEL",
                        at,
                        format!("this <{name}> has no text; say what it does in `aria-label`"),
                    );
                }
            }
            _ => {}
        }
        let focusable = matches!(
            name.as_str(),
            "button" | "input" | "select" | "textarea" | "summary"
        ) || (name == "a" && tag.get("href").is_some());
        let index_value = tag
            .get("tabindex")
            .map(|value| value.trim_matches(['{', '}', '"', ' ']).to_owned());
        if index_value
            .as_ref()
            .and_then(|value| value.parse::<i32>().ok())
            .is_some_and(|value| value > 0)
        {
            report.warn(
                "GLINT_A11Y_KEYBOARD",
                at,
                "a positive `tabindex` breaks the order of Tab; use 0 and the order of the page",
            );
        }
        let acts = tag.get("onclick").is_some()
            || matches!(
                tag.get("role"),
                Some("button" | "link" | "checkbox" | "switch" | "tab" | "slider" | "menuitem")
            );
        if acts && !focusable && index_value.is_none() && !tag.spreads() {
            report.warn(
                "GLINT_A11Y_KEYBOARD",
                at,
                format!("this <{name}> reacts to a click but not to the keyboard; use a <button>"),
            );
        }
    }
}

/// Whether the tags before an element leave a `<label>` open.
fn in_label(before: &[Tag<'_>]) -> bool {
    before
        .iter()
        .rfind(|tag| tag.name.eq_ignore_ascii_case("label"))
        .is_some_and(|tag| !tag.closing)
}

/// A whole page: what it loads, and what the content security policy stops.
pub(super) fn page(report: &mut Report<'_>, package: Option<&[&str]>) {
    elements(report, Dialect::Html);
    let text = report.text;
    let tags = tags(text, Dialect::Html);
    let is = |tag: &Tag<'_>, name: &str| !tag.closing && tag.name.eq_ignore_ascii_case(name);
    if !tags
        .iter()
        .any(|tag| is(tag, "html") && tag.has_text("lang"))
    {
        report.warn(
            "GLINT_A11Y_LANGUAGE",
            0,
            "the page does not say its language; write <html lang=\"en\">",
        );
    }
    if !tags
        .iter()
        .any(|tag| is(tag, "title") && !text[tag.end..].trim_start().starts_with("</"))
    {
        report.warn(
            "GLINT_A11Y_LABEL",
            0,
            "the page has no <title>; a screen reader reads it when the surface opens",
        );
    }
    for tag in tags.iter().filter(|tag| !tag.closing) {
        let at = tag.start;
        if is(tag, "script") && tag.get("src").is_none() {
            report.error(
                "GLINT_LINT_INLINE_SCRIPT",
                at,
                "inline scripts do not run in Glint; put the code in a file of the theme",
            );
        }
        if let Some((name, _)) = tag
            .attributes
            .iter()
            .find(|(name, _)| name.starts_with("on") && name.len() > 4)
        {
            report.error(
                "GLINT_LINT_INLINE_SCRIPT",
                at,
                format!("`{name}` does not run in Glint; add the listener in a script file"),
            );
        }
        if is(tag, "style") || tag.get("style").is_some() {
            report.error(
                "GLINT_LINT_INLINE_STYLE",
                at,
                "inline styles are ignored in Glint; put them in a stylesheet of the theme",
            );
        }
        if tag.is(&["iframe", "frame", "object", "embed"]) {
            report.error(
                "GLINT_LINT_FORBIDDEN_ELEMENT",
                at,
                format!("<{}> does not work in Glint", tag.name),
            );
        }
        let Some(package) = package else { continue };
        for name in ["src", "href"] {
            let Some(value) = tag.get(name).filter(|_| !is(tag, "a")) else {
                continue;
            };
            let Some(path) = resolve(report.file, value) else {
                continue;
            };
            if matches!(super::extension(&path), "ts" | "tsx" | "jsx" | "mts") {
                report.error(
                    "GLINT_LINT_NOT_BUILT",
                    at,
                    format!("{value} is source code; run `glint theme build` first"),
                );
            } else if !package.contains(&path.as_str()) {
                report.error(
                    "GLINT_LINT_MISSING_FILE",
                    at,
                    format!("{value} is not in the theme"),
                );
            }
        }
    }
}
