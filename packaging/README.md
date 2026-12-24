# Packaging

How Glint becomes something to install, on each system. Nothing here has been
published, and nothing is signed. The
[release dry run](../.github/workflows/release-dry-run.yml) builds all three,
installs, uses and removes them on hosted machines, and throws them away.

| System | Recipe | Contains | Tried on |
|---|---|---|---|
| Windows 11 | [`windows/glint.iss`](windows/glint.iss), Inno Setup 6 | command line, core, manager | hosted Windows Server 2025, as administrator and as a standard user |
| Arch Linux | [`linux/aur/PKGBUILD`](linux/aur/PKGBUILD) | command line, core | an Arch container without a desktop |
| macOS 13 or later, Apple silicon | [`macos/bundle.sh`](macos/bundle.sh) | command line, core | the hosted Mac |

On Linux and macOS there is no manager and no surface on the desktop yet: the
package brings the command line and the core. No package has been tried by a
person on real hardware ([test matrix](../docs/quality/test-matrix.md)).

## The same everywhere

- **For one user.** No service and no elevation. On Arch the programs are
  installed for the computer; what Glint does on a desktop still belongs to the
  user who starts it.
- **Start at sign-in** (COR-008). The first start adds one entry of the user:
  the value `Glint` under `HKCU\...\CurrentVersion\Run` on Windows,
  `~/.config/autostart/glint.desktop` on Linux,
  `~/Library/LaunchAgents/com.astraive.glint.plist` on macOS. To opt out, put
  this into `config.toml` and start Glint again, or switch the entry off in the
  system's own settings:

  ```toml
  [app]
  startup = "manual"
  ```

  Hyprland, Sway and Niri read such entries only with a tool like `dex`.
  A core built without the feature `packaged` never adds an entry, and neither
  does one with `GLINT_HOME` set.
- **Removing it.** `glint-daemon --uninstall` stops the core, removes that
  entry, undoes a change that was cut short and brings the wallpapers from
  before a slideshow back. The Windows uninstaller runs it. On Linux and macOS
  each user does so before the package or the app goes. Themes, profiles and
  settings stay. Installed themes are protected against changes, so to delete
  them as well, take that off first:

  ```powershell
  icacls "$env:LOCALAPPDATA\Glint\data\store" /remove:d '*S-1-1-0' /T /Q
  Remove-Item -Recurse "$env:LOCALAPPDATA\Glint", "$env:APPDATA\Glint"
  ```

  ```sh
  chmod -R u+w ~/.local/share/glint
  rm -rf ~/.local/share/glint ~/.config/glint ~/.cache/glint
  ```
- **What is inside.** Each build brings the licence texts of its dependencies
  (`THIRD-PARTY.txt`) and a CycloneDX SBOM (`glint.cdx.json`), both from
  [`bill_of_materials.py`](../scripts/release/bill_of_materials.py). Rust's standard
  library is one entry; the crates inside it are named in its notices only. What the
  C runtime of the compiler adds on Windows is not listed.

## Windows

The manager needs the WebView2 Runtime, which Windows 11 brings along. Where it
is missing, the installer says so and offers Microsoft's download page; it
downloads nothing itself. The programs need no Visual C++ runtime. A `.glint`
file opens in the manager. Windows may warn about the installer, because it is
not signed.

## Linux

`packaging/linux/aur` is ready to be pushed to the AUR as `glint-git`. That
needs the owner's AUR account. After a change to the `PKGBUILD`, write
`.SRCINFO` again with `makepkg --printsrcinfo`; the dry run compares them.

[`check-libraries.sh`](linux/check-libraries.sh) compares every library that the
programs load with the packages the recipe depends on. Today these are glibc and
libgcc only. When a program starts to use GTK or WebKitGTK, the check fails until
the recipe names the exact package, for example `webkitgtk-6.0`. An Arch package
is built against that day's libraries, so it has to be rebuilt when one of them
changes its ABI.

Other formats were looked at and are not built:

| Format | Finding |
|---|---|
| `.deb`, `.rpm` | Possible. The programs need nothing beyond glibc 2.39 or later of the build machine, so an old enough one has to build them. Worth it once there is a surface to show. |
| Flatpak | Does not fit. The sandbox hides other programs' windows, the compositor's IPC sockets, `gsettings` of the host and the user's autostart directory. With holes for all of them little sandbox is left. A theme manager without the desktop part could be one. |
| AppImage | Nothing on it speaks against it, but it updates itself outside the package manager, and Glint has no updater. |

These do not behave alike, and Glint will not claim so: what a package can reach
is part of its [capabilities](../docs/spec/capabilities-v1.md) on that system.

## macOS

`bundle.sh` seals the app ad hoc, which Apple silicon needs to run it at all.
Gatekeeper refuses it on another Mac, and nothing here goes round that.
With the owner's Developer ID certificate:

```sh
GLINT_SIGN_IDENTITY="Developer ID Application: ..." packaging/macos/bundle.sh target/release documents out 0.1.0
ditto -c -k --keepParent out/Glint.app Glint.zip
xcrun notarytool submit Glint.zip --keychain-profile glint --wait
xcrun stapler staple out/Glint.app
```

An app that was downloaded and not moved is run by macOS from a random read-only
place. Glint does not register that one for the sign-in; its log says to move the
app to Applications.

Nobody has run these four commands yet. The minimum version, 13.0, is a
placeholder until MAC-007 decides it.

## Signing (REL-007)

The certificates do not exist, so the checklist reports the signatures as not
run. Once they do, signing belongs into a job with a protected environment that
runs only for a reviewed tag, never into the dry run: `signtool` for the three
programs and the installer on Windows, the commands above on macOS.
