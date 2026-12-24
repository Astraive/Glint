//! How long packing, installing and browsing take with the real `glint`
//! (PERF-003): whole commands, from start to exit. Not a promise:
//! `docs/quality/distribution-timings.md` records one run with its environment.
//!
//! Browsing needs a server that the program trusts, which only Linux can have
//! (`SSL_CERT_FILE`); the rest runs everywhere. Run with
//! `cargo bench -p glint-cli --bench distribution`.

#[path = "../../../crates/glint-sources/tests/support/mod.rs"]
mod remote;
#[path = "../tests/support/online.rs"]
mod server;
#[path = "../tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use remote::Reply;
use serde_json::{Value, json};
use server::{Fixture, OK, RAW, entry};
use support::home::Home;
use support::project::Project;

const RUNS: usize = 21;

fn report(what: &str, step: &str, mut times: Vec<Duration>) {
    times.sort();
    println!(
        "| {what} | {step} | {:.1} | {:.1} |",
        times[times.len() / 2].as_secs_f64() * 1e3,
        times[times.len() - 1].as_secs_f64() * 1e3
    );
}

/// The time `glint ARGS --json` takes, and what it said.
fn glint(home: &Home, args: &[&str]) -> (Duration, Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_glint"));
    command
        .args(args)
        .arg("--json")
        .env("GLINT_HOME", home.root())
        .current_dir(home.work());
    let start = Instant::now();
    let output = command.output().unwrap();
    let time = start.elapsed();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{args:?}\n{text}");
    (time, serde_json::from_str(&text).unwrap())
}

/// A small PNG header and bytes that do not compress, like a picture.
fn picture(seed: usize, bytes: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64 ^ (seed as u64 + 1);
    let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
    while picture.len() < bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        picture.extend_from_slice(&state.to_le_bytes());
    }
    picture.truncate(bytes);
    picture
}

/// Pack, install, install again, export and remove a theme from the
/// `declarative` template with `count` pictures of `bytes` each.
fn packages(count: usize, bytes: usize) {
    let project = Project::new("bench", "declarative");
    let assets = project.path().join("assets");
    fs::create_dir_all(&assets).unwrap();
    for number in 0..count {
        let file = assets.join(format!("picture-{number}.png"));
        fs::write(file, picture(number, bytes)).unwrap();
    }
    let home = Home::new();
    let source = project.path().display().to_string();
    let archive = home.work().join("bench.glint").display().to_string();
    let exported = home.work().join("exported.glint").display().to_string();
    let pack = ["theme", "pack", "-o", &archive, &source];
    let packed = glint(&home, &pack).1;
    let id = packed["data"]["package"]["id"].as_str().unwrap();
    let size = fs::metadata(&archive).unwrap().len();
    let what = format!("{count} pictures, {:.1} MB", size as f64 / 1e6);

    let steps: [(&str, &[&str]); 5] = [
        ("`theme pack`", &pack),
        ("`theme import`", &["theme", "import", &archive]),
        ("`theme import` again", &["theme", "import", &archive]),
        ("`theme export`", &["theme", "export", "-o", &exported, id]),
        ("`theme remove`", &["theme", "remove", id]),
    ];
    let mut times = vec![Vec::new(); steps.len()];
    for _ in 0..RUNS {
        for (position, (_, args)) in steps.iter().enumerate() {
            times[position].push(glint(&home, args).0);
        }
    }
    for ((step, _), times) in steps.iter().zip(times) {
        report(&what, step, times);
    }
}

/// Browse and search a registry with `count` themes, with its index asked for
/// again and from the cache.
fn registry(count: usize) {
    let (fixture, _) = Fixture::new();
    let words = ["Mono", "Carbon", "Midnight", "Graphite", "Lantern"];
    let packages: Vec<Value> = (0..count)
        .map(|number| {
            let word = words[number % words.len()];
            let id = format!(
                "dev.author-{}.{}-{number}",
                number % 97,
                word.to_lowercase()
            );
            let path = format!("themes/{id}.glint");
            let digest = format!("{number:064x}");
            entry(&id, &format!("{word} {number}"), "1.0.0", &path, &digest)
        })
        .collect();
    let index = json!({
        "schemaVersion": 1, "registryId": "official", "name": "official", "packages": packages,
    })
    .to_string();
    let what = format!("{count} themes, {:.1} MB index", index.len() as f64 / 1e6);
    fixture.internet.serve(
        &format!("{RAW}/Astraive/glint-library/main/registry.json"),
        Reply::body(index),
    );
    let steps: [(&str, &[&str]); 3] = [
        ("`registry sync`", &["registry", "sync"]),
        ("`theme browse`", &["theme", "browse"]),
        ("`theme search midnight`", &["theme", "search", "midnight"]),
    ];
    for (step, args) in steps {
        let times = (0..RUNS)
            .map(|_| {
                let start = Instant::now();
                fixture.glint(args, OK, None);
                start.elapsed()
            })
            .collect();
        report(&what, step, times);
    }
}

fn main() {
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    println!(
        "{} {}, {cores} logical CPUs, {RUNS} runs each",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    for file in ["/etc/os-release", "/proc/cpuinfo"] {
        let text = fs::read_to_string(Path::new(file)).unwrap_or_default();
        let named = |line: &&str| line.starts_with("PRETTY_NAME") || line.starts_with("model name");
        if let Some(line) = text.lines().find(named) {
            println!("{line}");
        }
    }
    println!("| What | Step | Median ms | Slowest ms |");
    println!("|---|---|---:|---:|");
    let home = Home::new();
    let start = (0..RUNS).map(|_| glint(&home, &["version"]).0).collect();
    report("nothing", "`version`", start);
    packages(10, 20_000);
    packages(1_000, 50_000);
    if cfg!(target_os = "linux") {
        registry(1_000);
        registry(10_000);
    }
}
