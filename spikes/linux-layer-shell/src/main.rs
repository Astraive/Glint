//! SPK-003 throwaway spike: a 44 px GTK 4 layer-shell panel hosting WebKitGTK
//! with the SPK-001 panel page, a clock and the compositor's workspace list.
//!
//! Not product code: it lives under `spikes/`, is never shipped and must not
//! be imported by `crates/` or `apps/`. Findings:
//! `docs/research/spikes/linux-layer-shell.md`.

use std::process::ExitCode;

// Only the host uses all of it; the tests run everywhere.
#[cfg_attr(not(all(target_os = "linux", feature = "gtk")), allow(dead_code))]
mod bundle;
#[cfg(all(target_os = "linux", feature = "gtk"))]
mod host;

const USAGE: &str = "usage: spike-linux-layer-shell [--smoke] [--output <connector>] [--theme <directory>]\n\
  (no flags)           show the panel until its Quit button or a signal\n\
  --smoke              probe the policy, print observations and exit\n\
  --output <connector> put the panel on this output, for example DP-1\n\
  --theme <directory>  show this theme's panel through the glint:// asset origin";

fn main() -> ExitCode {
    let options = match bundle::parse_args(std::env::args().skip(1), "--output") {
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
    run(&options)
}

#[cfg(all(target_os = "linux", feature = "gtk"))]
fn run(options: &bundle::Options) -> ExitCode {
    host::run(options)
}

#[cfg(not(all(target_os = "linux", feature = "gtk")))]
fn run(_options: &bundle::Options) -> ExitCode {
    // Report unsupported, never fake success.
    eprintln!("unsupported: build on Linux with `--features gtk`");
    ExitCode::from(2)
}
