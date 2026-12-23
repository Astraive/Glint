# Distribution timings

How long packing, installing and browsing take (PERF-003). One recorded run on the
build machines of GitHub Actions, as a starting point to compare with. Nothing here
is a promise, a limit that a test holds, or a statement about your computer.

Every number is a whole command of an optimized build of `glint` with `--json`, from
start to exit, 21 times: the median and the slowest. No core was running, so each
command also opens the store. The first row, `version`, is what starting the program
costs by itself.

- Measured on 2026-12-23 at commit `eb2786b`, in
  [this run](https://github.com/Astraive/Glint/actions/runs/51439280274), with Rust 1.95.0
  and the `bench` profile.
- Again: `cargo bench -p glint-cli --bench distribution`
  ([source](../../apps/cli/benches/distribution.rs)). It prints these tables.

## Ubuntu 26.04, x86-64

Image `ubuntu-26.04` 20261214.36.1, 4 logical CPUs, Intel Xeon Platinum 8370C at
2.80 GHz, on a virtual machine.

| What | Step | Median ms | Slowest ms |
|---|---|---:|---:|
| nothing | `version` | 0.9 | 1.3 |
| 10 pictures, 0.2 MB | `theme pack` | 7.6 | 8.2 |
| 10 pictures, 0.2 MB | `theme import` | 5.9 | 15.3 |
| 10 pictures, 0.2 MB | `theme import` again | 5.2 | 5.4 |
| 10 pictures, 0.2 MB | `theme export` | 4.9 | 5.1 |
| 10 pictures, 0.2 MB | `theme remove` | 4.1 | 4.7 |
| 1000 pictures, 50.1 MB | `theme pack` | 1042.8 | 1068.8 |
| 1000 pictures, 50.1 MB | `theme import` | 178.5 | 226.5 |
| 1000 pictures, 50.1 MB | `theme import` again | 344.0 | 349.9 |
| 1000 pictures, 50.1 MB | `theme export` | 260.0 | 279.1 |
| 1000 pictures, 50.1 MB | `theme remove` | 25.7 | 27.8 |
| 1000 themes, 0.3 MB index | `registry sync` | 54.0 | 85.9 |
| 1000 themes, 0.3 MB index | `theme browse` | 10.8 | 13.4 |
| 1000 themes, 0.3 MB index | `theme search midnight` | 8.2 | 13.6 |
| 10000 themes, 2.9 MB index | `registry sync` | 161.9 | 165.4 |
| 10000 themes, 2.9 MB index | `theme browse` | 103.7 | 111.2 |
| 10000 themes, 2.9 MB index | `theme search midnight` | 71.0 | 72.9 |

## Windows Server 2025, x86-64

Image `windows-2025-vs2026` 20261213.340.1, 4 logical CPUs, on a virtual machine. The
run did not record the processor.

| What | Step | Median ms | Slowest ms |
|---|---|---:|---:|
| nothing | `version` | 11.0 | 17.8 |
| 10 pictures, 0.2 MB | `theme pack` | 152.2 | 179.5 |
| 10 pictures, 0.2 MB | `theme import` | 144.3 | 306.0 |
| 10 pictures, 0.2 MB | `theme import` again | 119.6 | 129.9 |
| 10 pictures, 0.2 MB | `theme export` | 127.1 | 140.9 |
| 10 pictures, 0.2 MB | `theme remove` | 128.8 | 148.6 |
| 1000 pictures, 50.1 MB | `theme pack` | 3996.6 | 5004.1 |
| 1000 pictures, 50.1 MB | `theme import` | 2343.4 | 2926.8 |
| 1000 pictures, 50.1 MB | `theme import` again | 2751.6 | 3463.4 |
| 1000 pictures, 50.1 MB | `theme export` | 2909.1 | 3476.4 |
| 1000 pictures, 50.1 MB | `theme remove` | 970.8 | 1077.9 |

## What was measured

- **Pictures.** A theme from the `declarative` template with that many pictures of
  20 KB (the small one) or 50 KB, whose bytes do not compress. `theme import` again
  is the same archive while it is installed: Glint checks every installed file.
- **Themes.** A registry with that many entries. `registry sync` downloads its whole
  index over TLS from a server on the same computer, so the time of a real network is
  not in it. `theme browse` and `theme search` read the cached index and print the
  result as JSON.

Not measured: Windows with a registry, because `glint` trusts the test server on Linux
only; macOS; a physical computer; a running core.
