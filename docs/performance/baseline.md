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

Of 24 December 2026, with debug builds, on GitHub's hosted runners. Those are virtual
machines without a graphics card.

| | Ubuntu 26, image 20261214.36.1 | Windows Server 2025 (10.0.26100), image 20261213.340.1 |
|---|---|---|
| Computer | AMD EPYC 9V74, 4 processors, 16 GB | AMD EPYC 9V45, 4 processors, 16 GB |
| Engine | Chrome 159, headless | Chrome 159, headless |
| First start of the core, with a new home folder | 43 ms | 284 ms |
| Later starts, the median of five | 31 ms | 107 ms |
| Changing the theme through the running core | 166 ms (45 to 175) | 213 ms (123 to 389) |
| The core, idle for 15 s | 0.33 % of one processor, 14.4 MiB | 0.61 % of one processor, 5.2 MiB |
| Renderer processes of the default theme, 6 of its 11 surfaces open | 7, and one for the preview's own page | 9, and one for the preview's own page |
| First paint of its panel | 324 ms | 344 ms |
| All these renderers together, idle for 15 s | 0.40 % of one processor, 123.7 MiB | 0.41 % of one processor, 201.1 MiB |
| The open launcher | a frame every 16.7 ms, also at the 95th percentile | the same |
| The closed launcher | no frames | no frames |

## Not measured

- **A native host.** None shows themes yet, so the themes run in the preview, in a
  headless Chrome or Edge. A host with a window per surface will cost something else.
- **Windows 11 on a real computer.** The runners have no graphics card and share their
  processors, so paint times and the pace of animations say little about a desktop.
- **Battery.** That needs a laptop.
- **Suspending closed surfaces.** Glint does not do that yet (RND-005). A closed surface
  of the preview keeps its page.
