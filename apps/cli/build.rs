//! Pack the bundled default theme (`themes/default`) into `OUT_DIR` with the
//! deterministic `glint-package` writer, so `src/default_theme.rs` can embed
//! it with `include_bytes!` (CLI-002). The archive bytes depend only on the
//! theme's files, so every build of the same sources embeds the same digest,
//! and `glint safe-mode` never depends on the repository or the store.
//!
//! Also list the files of `glint theme create` for `src/scaffold.rs`
//! (CRT-001): the templates, and the SDK and the build tool that a new theme
//! carries with it because they are not on npm.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let repository = manifest_dir.join("../..");
    println!("cargo:rerun-if-changed=build.rs");

    let theme = repository.join("themes/default");
    let out = out_dir.join("default-theme.glint");
    println!("cargo:rerun-if-changed={}", theme.display());
    if let Err(error) = glint_package::pack_directory(&theme, &out) {
        panic!(
            "cannot pack the bundled default theme {}: {error}",
            theme.display()
        );
    }

    let mut files = scaffold(&manifest_dir.join("templates"), &repository);
    files.sort();
    let mut list = String::from("&[\n");
    for (group, path, text) in &files {
        writeln!(list, "({group:?}, {path:?}, {text:?}),").expect("write to a string");
    }
    list.push(']');
    fs::write(out_dir.join("scaffold.rs"), list).expect("write scaffold.rs");
}

type Files = Vec<(String, String, String)>;

fn read(path: &Path) -> String {
    println!("cargo:rerun-if-changed={}", path.display());
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
        .replace("\r\n", "\n")
}

/// Every file below `folder` for `group`, as `prefix` and its path, changed by
/// `edit`.
fn add(
    files: &mut Files,
    group: &str,
    folder: &Path,
    prefix: &str,
    edit: &dyn Fn(String) -> String,
) {
    println!("cargo:rerun-if-changed={}", folder.display());
    let entries = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", folder.display()));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("name");
        let target = format!("{prefix}{name}");
        if path.is_dir() {
            add(files, group, &path, &format!("{target}/"), edit);
        } else {
            files.push((group.to_owned(), target, edit(read(&path))));
        }
    }
}

fn scaffold(templates: &Path, repository: &Path) -> Files {
    let mut files = Files::new();
    let same = |text: String| text;
    for group in ["react", "react-basic", "widget", "declarative"] {
        add(&mut files, group, &templates.join(group), "", &same);
    }
    // Git would read a file of that name in this repository.
    for (_, path, _) in &mut files {
        if path == "gitignore" {
            *path = ".gitignore".into();
        }
    }
    let tokens = read(&repository.join("themes/default/theme/tokens.json")).replace(
        "  \"$schema\": \"../../../schemas/glint-tokens-v1.schema.json\",\n",
        "",
    );
    for group in ["react-basic", "widget", "declarative", "react-full-shell"] {
        files.push((group.into(), "theme/tokens.json".into(), tokens.clone()));
    }

    // The full shell is the default theme itself under another name.
    let shell = "react-full-shell";
    let default = repository.join("themes/default");
    add(&mut files, shell, &default.join("src"), "src/", &same);
    add(&mut files, shell, &default.join("assets"), "assets/", &same);
    files.push((
        shell.into(),
        "LICENSE".into(),
        read(&default.join("LICENSE")),
    ));
    let manifest = read(&default.join("glint.json"))
        .replace("official.default", "local.__NAME__")
        .replace("\"Glint Default\"", "\"__TITLE__\"")
        .replace("\"name\": \"Astraive\"", "\"name\": \"Your name\"")
        .replace(
            "Bundled fallback theme: graphite and polished silver. Works offline and needs no system capability.",
            "A whole shell, started from Glint's default theme.",
        );
    assert!(!manifest.contains("Default") && !manifest.contains("Bundled"));
    let version = |line: &str| line.starts_with("  \"version\":");
    let manifest: String = manifest
        .lines()
        .map(|line| {
            if version(line) {
                "  \"version\": \"0.1.0\","
            } else {
                line
            }
        })
        .flat_map(|line| [line, "\n"])
        .collect();
    files.push((shell.into(), "glint.json".into(), manifest));

    // The SDK with its types in one package, so that npm has nothing to look up.
    let sdk = |text: String| text.replace("\"@glint/types\"", "\"../types/index.ts\"");
    let packages = repository.join("packages");
    add(
        &mut files,
        "vendor",
        &packages.join("sdk/src"),
        "vendor/glint-sdk/src/",
        &sdk,
    );
    add(
        &mut files,
        "vendor",
        &packages.join("types/src"),
        "vendor/glint-sdk/types/",
        &same,
    );
    let build = "vendor/glint-theme-build/";
    let mut vendor = |path: String, text: String| files.push(("vendor".into(), path, text));
    vendor(
        format!("{build}build.mjs"),
        read(&packages.join("theme-build/build.mjs"))
            .replace("\"@glint/theme-schema/baseline\"", "\"./baseline.mjs\""),
    );
    // The manifest checks, with the constants they share with the SDK's types.
    vendor(
        format!("{build}manifest.mjs"),
        read(&packages.join("theme-build/manifest.mjs"))
            .replace("\"@glint/theme-schema\"", "\"./schema/validate.ts\""),
    );
    for file in [
        "codes",
        "generated/tokens",
        "json-helpers",
        "semver",
        "strict-json",
        "surfaces",
        "tokens",
        "validate",
    ] {
        vendor(
            format!("{build}schema/{file}.ts"),
            read(&packages.join(format!("theme-schema/src/{file}.ts")))
                .replace("\"@glint/types/surfaces\"", "\"./types.ts\""),
        );
    }
    vendor(
        format!("{build}schema/types.ts"),
        read(&packages.join("types/src/surfaces.ts")),
    );
    vendor(
        format!("{build}baseline.mjs"),
        read(&packages.join("theme-schema/src/baseline.mjs")).replace(
            "\"../data/browser-baseline.json\"",
            "\"./browser-baseline.json\"",
        ),
    );
    vendor(
        format!("{build}browser-baseline.json"),
        read(&packages.join("theme-schema/data/browser-baseline.json")),
    );
    vendor(
        "vendor/glint-sdk/API.md".into(),
        // The links lead into the repository.
        read(&packages.join("sdk/API.md"))
            .replace("](../../", "](https://github.com/Astraive/Glint/blob/main/"),
    );
    let license = read(&repository.join("LICENSE"));
    for folder in ["vendor/glint-sdk/", build] {
        vendor(format!("{folder}LICENSE"), license.clone());
    }
    vendor("vendor/glint-sdk/package.json".into(), SDK_PACKAGE.into());
    vendor(format!("{build}package.json"), BUILD_PACKAGE.into());
    for (_, path, text) in &files {
        assert!(
            !text.contains("workspace:"),
            "{path} points into the workspace"
        );
    }
    files
}

const SDK_PACKAGE: &str = r#"{
  "name": "@glint/sdk",
  "version": "0.0.0",
  "private": true,
  "license": "MIT",
  "type": "module",
  "exports": {
    ".": "./src/index.ts",
    "./react": "./src/react.ts",
    "./mock": "./src/mock.ts"
  },
  "peerDependencies": {
    "react": "^19.0.0"
  }
}
"#;

const BUILD_PACKAGE: &str = r#"{
  "name": "@glint/theme-build",
  "version": "0.0.0",
  "private": true,
  "license": "MIT",
  "type": "module",
  "bin": {
    "glint-theme-build": "./build.mjs"
  },
  "exports": {
    ".": "./build.mjs"
  },
  "peerDependencies": {
    "vite": "^8.4.4"
  }
}
"#;
