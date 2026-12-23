//! SPK-005 throwaway spike: a borderless AppKit window hosting WKWebView with
//! the SPK-001 panel page, and a wallpaper setter that restores what it found.
//!
//! Not product code: it lives under `spikes/`, is never shipped and must not
//! be imported by `crates/` or `apps/`. Findings:
//! `docs/research/spikes/macos-overlay.md`.

use std::process::ExitCode;

// Shared with the other WebKit spike. Only the host uses all of it; the tests
// run everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[path = "../../linux-layer-shell/src/bundle.rs"]
mod bundle;
#[cfg(target_os = "macos")]
mod host;

const USAGE: &str = "usage: spike-macos-overlay [--smoke] [--wallpaper <image>] [--theme <directory>]\n\
  (no flags)          show the panel until its Quit button or a signal\n\
  --smoke             probe the policy, print observations and exit\n\
  --wallpaper <image> with --smoke: set this wallpaper on the main screen, then restore the old one\n\
  --theme <directory> show this theme's panel through the glint:// asset origin";

fn main() -> ExitCode {
    let options = match bundle::parse_args(std::env::args().skip(1), "--wallpaper") {
        Ok(options) => options,
        Err(error) => {
            eprintln!("error: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if options.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if options.value.is_some() && !options.smoke {
        eprintln!("error: --wallpaper needs --smoke, which restores the old wallpaper\n{USAGE}");
        return ExitCode::from(2);
    }
    run(&options)
}

#[cfg(target_os = "macos")]
fn run(options: &bundle::Options) -> ExitCode {
    host::run(options)
}

#[cfg(not(target_os = "macos"))]
fn run(_options: &bundle::Options) -> ExitCode {
    // Report unsupported, never fake success.
    eprintln!("unsupported: this spike runs on macOS only");
    ExitCode::from(2)
}
