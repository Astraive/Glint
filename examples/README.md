# Example themes

Three small themes to read, change and take apart. They are written for this
repository, artwork and font included, and are under its [MIT license](../LICENSE);
nothing in them was taken from anywhere else.

| Example | What it is | Build |
|---|---|---|
| [`declarative-theme`](declarative-theme/README.md) | "Graphite": a panel and a launcher of plain HTML and CSS | none |
| [`react-theme`](react-theme/README.md) | "Quicksilver": a panel, a launcher and a control center in React | `pnpm --filter @glint/example-react-theme build` |
| [`widget`](widget/README.md) | "Mercury": a clock on the desktop, with a font of its own | `pnpm --filter @glint/example-widget build` |

The [recipes](../docs/recipes.md) explain one part at a time and point into these
files. CI builds, checks, packs and imports all three without a network
(`cargo test -p glint-cli --test examples_roundtrip -- --ignored`) and compares
pictures of them.

They run in Glint's own checks and in a browser. No version of Glint shows a
theme on the desktop yet, so what each system will do with them is what its
README expects, not something that was seen.
