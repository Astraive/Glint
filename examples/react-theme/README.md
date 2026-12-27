# Quicksilver

A panel, a launcher and a control center on [`@glint/sdk`](../../packages/sdk/README.md)
and React. In this repository, after `pnpm install`:

```text
pnpm --filter @glint/example-react-theme build
glint theme validate examples/react-theme --strict
glint theme pack examples/react-theme -o quicksilver.glint
glint theme import quicksilver.glint
glint theme use example.quicksilver
```

For a theme of your own outside this repository, start with
`glint theme create NAME --template react-basic`; it brings the SDK along.

`src/<surface>/` has the page of each surface, `src/shared/` what they share.
Each control asks for a reading and says what is missing instead of showing
something made up: try it with the [mock host](../../packages/sdk/API.md#createmockhostoptions).

| System | What to expect |
|---|---|
| Windows | A panel on each monitor that other windows make room for, volume, battery and network. No workspaces: Windows has no public interface for them |
| Hyprland, Sway, Niri | The same with workspaces, on compositors with layer-shell |
| GNOME | No layer-shell, so no panel; launcher and control center as windows |
| macOS | The menu bar stays. The panel sits below it; the launcher and the control center float |

A system that cannot place a surface leaves it out, and everything else works on.
