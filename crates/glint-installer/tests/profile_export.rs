//! Profile packages (PRF-006): private values stay out, themes are named, and
//! embedded only with the user's consent and a license that allows it.
//!
//! Run with `cargo test -p glint-installer --test profile_export`.

mod support;

use std::fs;
use std::path::Path;

use glint_installer::{ErrorCode, Installer};
use glint_package::{
    ErrorCode as PackageCode, PackageLimits, archive_files, inspect_archive_in, pack_directory,
    read_profile_archive,
};
use glint_schema::{Wallpaper, parse_profile};
use support::{Home, write_theme};

const PROFILE: &str = "work-setup";
const SECRET: &str = "user-assets/somebody-family.png";

fn install(home: &Home, installer: &mut Installer, id: &str, license: &str) -> String {
    let dir = home.sources.join(id);
    write_theme(&dir, id, "1.0.0");
    let manifest = dir.join("glint.json");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("\"MIT\"", &format!("{license:?}"))).unwrap();
    let archive = home.sources.join(format!("{id}.glint"));
    pack_directory(&dir, &archive).unwrap();
    let staged = home.stage_path(installer, archive);
    installer
        .install(staged.candidate, staged.origin)
        .unwrap()
        .digest
}

/// The profile file, with values that belong to this computer.
fn personalise(home: &Home) {
    let path = home.paths.profile_dir(PROFILE).join("profile.json");
    let mut profile = parse_profile(&fs::read_to_string(&path).unwrap()).unwrap();
    profile.wallpaper = Some(Wallpaper::UserFile {
        path: SECRET.to_owned(),
    });
    let text = profile.to_json_string().replacen(
        "{\n",
        "{\n  \"monitors\": { \"display-acme-4711\": { \"panel\": { \"height\": 40 } }, \
         \"primary\": { \"panel\": { \"height\": 44 } } },\n",
        1,
    );
    parse_profile(&text).unwrap();
    fs::write(&path, text).unwrap();
}

fn files(package: &Path) -> Vec<String> {
    archive_files(package, &PackageLimits::default())
        .unwrap()
        .into_iter()
        .map(|file| file.path)
        .collect()
}

#[test]
fn private_values_stay_out_and_themes_are_only_named_by_default() {
    let home = Home::new();
    let mut installer = home.open();
    let digest = install(&home, &mut installer, "dev.example.midnight", "MIT");
    installer.create_profile(PROFILE, &digest).unwrap();
    personalise(&home);
    let out = home.sources.join("work.profile.glint");

    // Asking first writes nothing.
    let plan = installer.export_profile(PROFILE, &[], None).unwrap();
    assert!(plan.archive.is_none());
    assert_eq!(plan.removed, ["/wallpaper", "/monitors/display-acme-4711"]);
    let [theme] = plan.themes.as_slice() else {
        panic!("{:?}", plan.themes);
    };
    assert_eq!(theme.digest, digest);
    assert_eq!(theme.license, "MIT");
    assert!(theme.redistributable && !theme.bundled && !theme.embedded);

    let export = installer.export_profile(PROFILE, &[], Some(&out)).unwrap();
    assert_eq!(export.themes, plan.themes);
    assert_eq!(export.removed, plan.removed);
    let written = export.archive.unwrap();
    assert_eq!(written.path, out);
    assert_eq!(written.size, fs::metadata(&out).unwrap().len());

    assert_eq!(files(&out), ["glint.json", "profile.json", "profile.lock"]);
    let package = read_profile_archive(&out, &PackageLimits::default()).unwrap();
    assert!(package.embedded.is_empty());
    assert_eq!(package.profile.wallpaper, None);
    let monitors: Vec<&String> = package.profile.monitors.keys().collect();
    assert_eq!(monitors, ["primary"], "a portable monitor name stays");
    assert_eq!(package.lock.packages[0].origin.as_str(), "local");
    for text in [
        package.profile.to_json_string(),
        package.lock.to_json_string(),
    ] {
        assert!(
            !text.contains("somebody") && !text.contains("acme"),
            "{text}"
        );
        assert!(
            !text.contains(&*home.sources.to_string_lossy()),
            "the path the theme was imported from: {text}"
        );
    }
    // The user's own file still has them.
    let own = home.paths.profile_dir(PROFILE).join("profile.json");
    assert!(fs::read_to_string(own).unwrap().contains(SECRET));

    // It is not a theme, and the theme reader says so.
    let error =
        inspect_archive_in(&out, &PackageLimits::default(), &installer.staging_root()).unwrap_err();
    assert_eq!(error.code(), PackageCode::InvalidManifest, "{error}");
    assert_eq!(
        error.manifest_error().unwrap().code().as_str(),
        "GLINT_MANIFEST_WRONG_KIND"
    );
}

/// Glint ignores a layout or token value it does not know in the user's own
/// file. It may say anything, so it does not leave the computer.
#[test]
fn values_glint_does_not_know_stay_out() {
    let home = Home::new();
    let mut installer = home.open();
    let digest = install(&home, &mut installer, "dev.example.midnight", "MIT");
    installer.create_profile(PROFILE, &digest).unwrap();
    let path = home.paths.profile_dir(PROFILE).join("profile.json");
    let text = fs::read_to_string(&path).unwrap().replacen(
        "{\n",
        r##"{
  "layout": {
    "panel": { "height": 44, "note": "C:\\Users\\somebody", "anchor": "C:\\somebody", "a/b~": 1 }
  },
  "monitors": {
    "primary": {
      "dock": { "visible": false, "margin": { "from": "/home/somebody" }, "width": 99999 },
      "panel": { "visible": "/home/somebody" }
    }
  },
  "workspaces": { "2": { "dock": { "visible": false, "note": "/home/somebody" } } },
  "tokenOverrides": {
    "font.family.base": "/home/somebody/font.ttf",
    "background.default": "#101114",
    "somebody.own": "#101114"
  },
"##,
        1,
    );
    parse_profile(&text).unwrap();
    fs::write(&path, text).unwrap();

    let out = home.sources.join("work.profile.glint");
    let export = installer.export_profile(PROFILE, &[], Some(&out)).unwrap();
    let mut removed = export.removed;
    removed.sort();
    assert_eq!(
        removed,
        [
            "/layout/panel/anchor",
            "/layout/panel/a~1b~0",
            "/layout/panel/note",
            "/monitors/primary/dock/margin",
            "/monitors/primary/dock/width",
            "/monitors/primary/panel/visible",
            "/tokenOverrides/font.family.base",
            "/tokenOverrides/somebody.own",
            "/workspaces/2/dock/note",
        ]
    );
    let profile = read_profile_archive(&out, &PackageLimits::default())
        .unwrap()
        .profile;
    assert_eq!(profile.layout["panel"].len(), 1);
    assert_eq!(profile.layout["panel"]["height"], 44);
    assert_eq!(profile.monitors["primary"]["dock"].len(), 1);
    assert_eq!(profile.token_overrides.len(), 1);
    assert!(!profile.to_json_string().contains("somebody"));
    assert!(fs::read_to_string(&path).unwrap().contains("somebody"));
}

#[test]
fn a_theme_is_embedded_only_when_it_is_named_and_its_license_allows_it() {
    let home = Home::new();
    let mut installer = home.open();
    let free = install(
        &home,
        &mut installer,
        "dev.example.free",
        "MIT OR GPL-3.0-only",
    );
    let closed = install(
        &home,
        &mut installer,
        "dev.example.closed",
        "LicenseRef-Proprietary",
    );
    installer.create_profile("free", &free).unwrap();
    installer.create_profile("closed", &closed).unwrap();
    let out = home.sources.join("out.glint");

    let export = installer
        .export_profile("free", std::slice::from_ref(&free), Some(&out))
        .unwrap();
    assert!(export.themes[0].embedded);
    let entry = format!("themes/{free}.glint");
    assert_eq!(
        files(&out),
        ["glint.json", "profile.json", "profile.lock", entry.as_str()]
    );
    let package = read_profile_archive(&out, &PackageLimits::default()).unwrap();
    assert_eq!(package.embedded.len(), 1);
    let copy = archive_files(&out, &PackageLimits::default())
        .unwrap()
        .into_iter()
        .find(|file| file.path == entry)
        .unwrap();
    assert_eq!(
        copy.size,
        fs::metadata(home.sources.join("dev.example.free.glint"))
            .unwrap()
            .len(),
        "the archive its author made, byte for byte"
    );

    // No permission: refused, also when only asking, and nothing is written.
    let before = fs::read(&out).unwrap();
    for dest in [None, Some(out.as_path())] {
        let error = installer
            .export_profile("closed", std::slice::from_ref(&closed), dest)
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::EmbedRefused, "{error}");
        assert!(error.to_string().contains("LicenseRef-Proprietary"));
    }
    assert_eq!(fs::read(&out).unwrap(), before);
    // It may still be named.
    let named = installer.export_profile("closed", &[], Some(&out)).unwrap();
    assert!(!named.themes[0].redistributable && !named.themes[0].embedded);

    // Consent for one theme is not consent for another.
    let error = installer
        .export_profile("closed", &[free], None)
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::ProfileInvalid, "{error}");
}

#[test]
fn a_profile_that_cannot_be_exported_says_why() {
    let home = Home::new();
    let mut installer = home.open();
    let digest = install(&home, &mut installer, "dev.example.midnight", "MIT");
    installer.create_profile(PROFILE, &digest).unwrap();

    let error = installer.export_profile("nobody", &[], None).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ProfileNotFound);
    let error = installer
        .export_profile(PROFILE, &[], Some(&home.sources))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::ExportDestinationInvalid);

    // Edited by hand to a release that is not locked.
    let path = home.paths.profile_dir(PROFILE).join("profile.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("1.0.0", "2.0.0")).unwrap();
    let error = installer.export_profile(PROFILE, &[], None).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ProfileInvalid, "{error}");
}

#[test]
fn a_damaged_theme_is_not_passed_on() {
    let home = Home::new();
    let mut installer = home.open();
    let digest = install(&home, &mut installer, "dev.example.midnight", "MIT");
    installer.create_profile(PROFILE, &digest).unwrap();
    home.damage_archive(&digest);
    let out = home.sources.join("out.glint");
    let error = installer
        .export_profile(PROFILE, &[digest], Some(&out))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::StoreCorrupt, "{error}");
    assert!(!out.exists());
}
