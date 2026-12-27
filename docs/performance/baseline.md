# What Glint costs

PERF-001 and PERF-002. `node tests/performance/measure.mjs target/release` prints how
long the core takes to start and to change the theme, and for each theme the renderers it
has, when its surfaces are painted and what they use while nobody does anything. Name
theme folders after the first argument to compare them.

The numbers belong to one computer and one build. There is no target to reach, and Glint
sends none of this anywhere. CI runs the script with a debug build on every change
and fails for one thing only: a theme that keeps more than a tenth of a processor busy
while nothing happens.

## First numbers

Of 24 December 2026, with debug builds, on GitHub's hosted runners
([run 51528918608](https://github.com/Astraive/Glint/actions/runs/51528918608)). Those are
virtual machines without a graphics card. That run as a whole failed, in a later step of its
Windows job that tests the manager's window; the measurements before it had finished.

| | Ubuntu 26, image 20261214.36.1 | Windows Server 2025 (10.0.26100), image 20261213.340.1 |
|---|---|---|
| Computer | AMD EPYC 9V45, 4 processors, 16 GB | AMD EPYC 9V74, 4 processors, 16 GB |
| Engine | Chrome 159, headless | Chrome 159, headless |
| First start of the core, with a new home folder | 40 ms | 638 ms |
| Later starts, the median of five | 29 ms | 124 ms |
| Changing the theme through the running core | 115 ms (37 to 122) | 310 ms (181 to 574) |
| The core, idle for 15 s | 0.33 % of one processor, 14.5 MiB | 0.31 % of one processor, 5.4 MiB |
| First paint of the default theme's panel | 332 ms | 372 ms |
| All renderers of the browser with the default theme, 6 of its 11 surfaces open, idle for 15 s | 0.20 % of one processor, 126.6 MiB | 0.41 % of one processor, 214.4 MiB |
| The same with only the clock of `examples/widget` | 0.07 % of one processor, 91.4 MiB | 0.71 % of one processor, 168.3 MiB |
| The open launcher | a frame every 16.7 ms | a frame every 16.7 ms |
| The closed launcher | no frames | no frames |

The browser had 8 to 10 renderer processes in this run, also for the single page of the
clock, because Chrome keeps some that show nothing. They are in the numbers above.

## Not measured

- **A native host.** None showed themes then, so the themes ran in the preview, in a
  headless Chrome or Edge. A host with a window per surface will cost something else.
- **Windows 11 on a real computer.** The runners have no graphics card and share their
  processors, so paint times and the pace of animations say little about a desktop.
- **Battery.** That needs a laptop.
- **Suspending closed surfaces.** Glint does not do that yet (RND-005). A closed surface
  of the preview keeps its page.
