//! Which themes may be passed on inside another package (PRF-006).

/// Licenses that let anyone pass on an unchanged copy without a further
/// condition Glint would have to meet (`docs/legal/license-policy.md`). The
/// copy keeps the author, the license and every notice of the original. MPL-2.0
/// is not one of them: whoever passes on a built form must also offer its
/// source (section 3.2).
pub const REDISTRIBUTABLE_LICENSES: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BlueOak-1.0.0",
    "CC-BY-4.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "Unicode-3.0",
    "Zlib",
];

/// Whether a manifest's `license` allows passing the theme on inside another
/// package. It must be an SPDX expression of [`REDISTRIBUTABLE_LICENSES`]:
/// one side of an `OR` is enough, an `AND` needs both. Anything else, free
/// text included, counts as no permission.
pub fn is_redistributable(license: &str) -> bool {
    let spaced = license.replace('(', " ( ").replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut rest = tokens.as_slice();
    any_of(&mut rest) == Some(true) && rest.is_empty()
}

/// `a OR b`; `None` when it is not an expression.
fn any_of(tokens: &mut &[&str]) -> Option<bool> {
    let mut allowed = all_of(tokens)?;
    while let ["OR", rest @ ..] = *tokens {
        *tokens = rest;
        allowed |= all_of(tokens)?;
    }
    Some(allowed)
}

/// `a AND b`, which binds tighter than `OR`.
fn all_of(tokens: &mut &[&str]) -> Option<bool> {
    let mut allowed = one(tokens)?;
    while let ["AND", rest @ ..] = *tokens {
        *tokens = rest;
        allowed &= one(tokens)?;
    }
    Some(allowed)
}

fn one(tokens: &mut &[&str]) -> Option<bool> {
    match *tokens {
        ["(", rest @ ..] => {
            *tokens = rest;
            let allowed = any_of(tokens)?;
            let [")", rest @ ..] = *tokens else {
                return None;
            };
            *tokens = rest;
            Some(allowed)
        }
        // The one exception the license policy knows; it only adds permissions.
        ["Apache-2.0", "WITH", "LLVM-exception", rest @ ..] => {
            *tokens = rest;
            Some(true)
        }
        [_, "WITH", _, rest @ ..] => {
            *tokens = rest;
            Some(false)
        }
        [")" | "OR" | "AND" | "WITH", ..] | [] => None,
        [id, rest @ ..] => {
            *tokens = rest;
            Some(REDISTRIBUTABLE_LICENSES.contains(id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_redistributable;

    #[test]
    fn known_permissive_expressions_are_redistributable() {
        for license in [
            "MIT",
            "CC-BY-4.0",
            "MIT OR GPL-3.0-only",
            "GPL-3.0-only OR (MIT AND Zlib)",
            "Apache-2.0 WITH LLVM-exception",
            "(MIT)",
        ] {
            assert!(is_redistributable(license), "{license}");
        }
    }

    #[test]
    fn everything_else_is_not() {
        for license in [
            "",
            "GPL-3.0-only",
            "MPL-2.0",
            "MIT AND MPL-2.0",
            "MIT AND CC-BY-NC-4.0",
            "MIT AND GPL-3.0-only OR CC-BY-NC-4.0",
            "GPL-2.0-only WITH Classpath-exception-2.0",
            "LicenseRef-Proprietary",
            "All rights reserved",
            "MIT, ask me first",
            "MIT License",
            "mit",
            "MIT OR",
            "(MIT",
            "MIT)",
            "OR MIT",
            "MIT MIT",
        ] {
            assert!(!is_redistributable(license), "{license}");
        }
    }
}
