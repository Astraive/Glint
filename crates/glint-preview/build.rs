//! Pack the bundled default theme, as `glint-daemon`'s build script does, for
//! the surfaces the preview shows after a theme kept crashing.

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let theme = manifest_dir.join("../../themes/default");
    let out =
        PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("default-theme.glint");
    println!("cargo:rerun-if-changed={}", theme.display());
    println!("cargo:rerun-if-changed=build.rs");
    if let Err(error) = glint_package::pack_directory(&theme, &out) {
        panic!("cannot pack {}: {error}", theme.display());
    }
}
