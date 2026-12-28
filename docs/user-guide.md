# User guide

How to get themes, use them, mix them and get back out of trouble.

> **Pre-release.** Glint has no published download yet, and no version shows a
> theme on the desktop yet: it installs, checks and remembers themes. Every
> command here exists and is checked against the program in CI. All names are
> *proposed* and can change until the first release.

Glint has a `glint` command, which works on every system and which this guide shows.
The [CLI reference](cli/reference.md) has every detail, and `glint --help` and
`glint theme install --help` explain themselves.

## The manager on Windows

On Windows there is also a manager, a window for the everyday part:

| Page | What you can do there |
|---|---|
| Home | See whether Glint runs and which theme is in use |
| Discover | Search the themes that your registries list and get one, or use an address: a link, a Git repository or another registry |
| Installed | Choose or drop a `.glint` file, see what the theme asks for before you install it, and use, update, pin, export or remove a theme |
| Customize | Make profiles: a theme for everything, others for single surfaces, your own colours, measures and places. You see what changes before you apply it |
| Preview | Look at one or two installed themes on a simulated desktop, go back to the theme from before, turn safe mode on |
| Integrations | See what your system offers and what the theme in use asks for |
| Settings | See what is set, turn safe mode on, undo a change that was cut off, save a report, stop Glint |

Your own colours, measures and places in a profile are set only there. Some things
need the command instead: exporting a profile, taking back a permission, and
making a theme. To change a setting, edit `config.toml`; the
manager shows it and does not write it.

## Get a theme

A theme is one `.glint` file. It contains pages and pictures, never a program,
and nothing in it runs while it is installed.

From a file that somebody gave you:

```sh
glint theme import ./quicksilver.glint
```

From a link, a Git repository or a registry:

```sh
glint theme install https://example.com/quicksilver.glint
glint theme install https://example.com/themes.git#v1.0.0:quicksilver
glint registry sync
glint theme search mono
glint theme browse
glint theme install official/mono
```

With a link, `--sha256` makes sure that you get the file its author meant:

```sh
glint theme install --sha256 6d3a5bdc9e0b0dbf5ad4f1ed8cd66c3d4f5a7e4c2b7e6ff2a93a1be1a2c0d9ef https://example.com/quicksilver.glint
```

Themes are not signed. "Official" means that a theme comes from Glint's own
library, not that somebody vouches for its author. That library has no theme
yet.

## Look at it before you use it

```sh
glint theme list
glint theme info example.quicksilver
```

`info` shows where the theme came from, which surfaces it has (panel, launcher,
control center and so on) and what it wants to read or change.

To look at a file on a simulated desktop in your browser, with made-up data and
without installing it:

```sh
glint theme preview ./quicksilver.glint
```

In the manager, the Preview page does that with installed themes.

## Use it

```sh
glint theme use example.quicksilver
```

If the new theme cannot be used, the old one stays. To go back to the theme from
before, or to the one that comes with Glint:

```sh
glint theme revert
glint theme use default
```

`glint theme` alone opens a list to choose from with the arrow keys;
`glint theme --lines` is the same for a screen reader.

## What a theme may do

A theme can only ask for things from a fixed list, such as the volume or the
battery. It cannot read files, start programs or reach the network. To see what
you allowed, and take it back at once:

```sh
glint permissions list
glint permissions revoke example.quicksilver system.audio.write
```

## Mix themes

A profile is your own combination: one theme for everything, and others for
single surfaces.

```sh
glint profile create --theme example.quicksilver evening
glint profile set-surface evening launcher example.graphite
glint profile use evening
glint profile list
```

`--clear` gives a surface back to the profile's theme:

```sh
glint profile set-surface --clear evening launcher
```

To give a profile to somebody else:

```sh
glint profile export -o evening.glint evening
```

It names the themes. `--embed-themes` copies them into the file, after asking,
and only those whose licence allows it.

## Keep, share and remove themes

```sh
glint theme update --check
glint theme update example.quicksilver
glint theme update --undo example.quicksilver
glint theme export -o quicksilver.glint example.quicksilver
glint theme remove example.graphite
```

`update --check` tells you what is newer and which permissions it adds. It
changes nothing. Without it, Glint shows what changes and asks once; that yes
also allows every new permission it names. In the manager you allow each one by
itself. `--undo` goes back. A theme that is in use is not removed, unless you add
`--fallback` to go to the default theme first.

## When something is wrong

1. **On Windows, press Ctrl+Alt+Shift+G** to switch all of Glint's surfaces off,
   and again to switch them on. **Ctrl+Alt+Shift+R** goes back to the default
   theme. Both work while a theme hangs.
2. **From a terminal**, on every system:

   ```sh
   glint safe-mode
   ```

   Glint uses its default theme until you choose another. Nothing is deleted.
3. **After a crash** while a theme was being applied, Glint puts your old
   settings back when it starts. If it says that something is left to do:

   ```sh
   glint recover
   ```
4. **To see what is going on:**

   ```sh
   glint status
   glint doctor
   glint doctor -o report.json
   ```

   The report replaces your user name, folders and computer name by itself; there
   is no switch for that to forget. Nothing is sent anywhere. Read the file, then
   attach it to an [issue](../SUPPORT.md) if you ask for help. Only
   `--include-sensitive` shows the real values.

## Start at sign-in

Once you have started an installed Glint, it starts again each time you sign in.
If you do not want that, put this into `config.toml`, stop Glint with
`glint-daemon --stop` and start it again, or switch Glint off among the
startup programs of your system:

```toml
[app]
startup = "manual"
```

Hyprland, Sway and Niri start such programs only with a tool like `dex`.

## Without a network

Installed themes, the default theme and `import` never need one. To make Glint ask
nobody for anything, put this into `config.toml`:

```toml
[network]
offline = true
```

## Where Glint keeps its files

| | Settings (`config.toml`) | Themes and profiles | Downloads that can be deleted |
|---|---|---|---|
| Windows | `%APPDATA%\Glint` | `%LOCALAPPDATA%\Glint\data` | `%LOCALAPPDATA%\Glint\cache` |
| Linux | `~/.config/glint` | `~/.local/share/glint` | `~/.cache/glint` |
| macOS | `~/Library/Application Support/Glint` | the same, in `data` | `~/Library/Caches/Glint` |

## Remove Glint

On Windows, remove Glint in Settings, under Installed apps. On Linux and macOS, each
person who used it runs this first, and then the package or the app can go:

```sh
glint-daemon --uninstall
```

On macOS that program is inside the app, at
`/Applications/Glint.app/Contents/MacOS/glint-daemon`.

This stops Glint and keeps it from starting at sign-in. A change that was cut short is
undone, and the wallpapers from before a slideshow come back. The Windows
uninstaller does the same. Your themes, profiles and settings stay;
[Packaging](../packaging/README.md#the-same-everywhere) says how to delete them too.

[What can be set](architecture/application-config.md) · [Make your own theme](publishing.md)
· [Recipes](recipes.md) · [What was tested where](platform-compatibility.md)
