//! How long an index takes to read and to search (REG-004), at 1,000 and
//! 10,000 entries. Not a promise: `docs/architecture/registries.md` records
//! one run with its environment.
//!
//! Run with `cargo bench -p glint-registry --bench search`.

use std::hint::black_box;
use std::time::{Duration, Instant};

use glint_registry::{newest, search};
use glint_schema::parse_registry_index;

const RUNS: usize = 101;
const WORDS: &[&str] = &["Mono", "Carbon", "Midnight", "Graphite", "Lantern"];

/// A synthetic index with names of realistic length.
fn index(entries: usize) -> String {
    let packages: Vec<String> = (0..entries)
        .map(|n| {
            let name = WORDS[n % WORDS.len()];
            let id = format!("dev.author-{}.{}-{n}", n % 97, name.to_lowercase());
            format!(
                r#"{{"id":"{id}","kind":"theme","name":"{name} {n}","version":"1.{}.0","path":"themes/{id}.glint","preview":"previews/{id}.png","platforms":["windows","linux","macos"],"integrity":"sha256:{n:064x}"}}"#,
                n % 7
            )
        })
        .collect();
    format!(
        r#"{{"schemaVersion":1,"registryId":"bench","name":"Bench","packages":[{}]}}"#,
        packages.join(",")
    )
}

/// The median and the slowest of [`RUNS`] calls.
fn measure<T>(mut call: impl FnMut() -> T) -> (Duration, Duration) {
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(call());
            start.elapsed()
        })
        .collect();
    times.sort();
    (times[RUNS / 2], times[RUNS - 1])
}

fn main() {
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    println!(
        "{} {}, {cores} logical CPUs, {RUNS} runs each",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("| Entries | Bytes | Step | Median ms | Slowest ms |");
    println!("|---:|---:|---|---:|---:|");
    for entries in [1_000, 10_000] {
        let text = index(entries);
        let parsed = parse_registry_index(&text).unwrap();
        assert_eq!(search(&parsed, "midnight 7").len(), {
            newest(&parsed)
                .iter()
                .filter(|entry| entry.id.contains("midnight") && entry.id.contains('7'))
                .count()
        });
        let report = |step: &str, (median, slowest): (Duration, Duration)| {
            println!(
                "| {entries} | {} | {step} | {:.3} | {:.3} |",
                text.len(),
                median.as_secs_f64() * 1e3,
                slowest.as_secs_f64() * 1e3
            );
        };
        report(
            "read and check the index",
            measure(|| parse_registry_index(&text).unwrap()),
        );
        report("list the newest", measure(|| newest(&parsed)));
        for query in ["mono", "midnight 7", "no such theme"] {
            report(
                &format!("search \"{query}\""),
                measure(|| search(&parsed, query)),
            );
        }
    }
}
