# What Glint costs

PERF-001 and PERF-002. `node tests/performance/measure.mjs target/release` prints how
long the core takes to start and to change the theme, and for each theme the renderers it
has, when its surfaces are painted and what they use while nobody does anything. Name
theme folders after the first argument to compare them.

The numbers belong to one computer and one build. There is no target to reach, and Glint
sends none of this anywhere. CI runs the script with a debug build on every change
and fails for one thing only: a theme that keeps more than a tenth of a processor busy
while nothing happens.

## Not measured

- **A native host.** None shows themes yet, so the themes run in the preview, in a
  headless Chrome or Edge. A host with a window per surface will cost something else.
- **Windows 11 on a real computer.** The runners have no graphics card and share their
  processors, so paint times and the pace of animations say little about a desktop.
- **Battery.** That needs a laptop.
- **Suspending closed surfaces.** Glint does not do that yet (RND-005). A closed surface
  of the preview keeps its page.
