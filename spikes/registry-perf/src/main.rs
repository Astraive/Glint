//! Local-only SPK-011 benchmark launcher and real package verification endpoint.
use std::{
    env,
    error::Error,
    path::Path,
    process::{Command, ExitCode},
};

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|v| v == "--verify-fixture") {
        if args.len() != 6 {
            return Err("expected artifact, staging directory, digest, id and version".into());
        }
        let package = glint_package::inspect_archive_in(
            Path::new(&args[1]),
            &glint_package::PackageLimits::default(),
            Path::new(&args[2]),
        )?;
        if package.sha256_hex() != args[3].to_string_lossy()
            || package.manifest.id != args[4].to_string_lossy()
            || package.manifest.version.to_string() != args[5].to_string_lossy()
        {
            return Err("fixture identity, version or SHA-256 mismatch".into());
        }
        return Ok(ExitCode::SUCCESS);
    }
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .args(["-I", "-B"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("benchmark.py"))
        .arg(env::current_exe()?)
        .args(args)
        .status()?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("registry performance spike: {error}");
        ExitCode::FAILURE
    })
}
