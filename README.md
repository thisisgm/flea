<p align="center">
  <img src="docs/images/icon.svg" width="72" height="72" alt="Flea">
</p>

<h1 align="center">Flea</h1>

<p align="center">
  <strong>The fastest GUI file manager on Linux.</strong>
</p>

<p align="center">
  <a href="#install"><img src="docs/images/distro-arch.svg" height="24" alt="Arch"></a>
  <a href="#install"><img src="docs/images/distro-fedora.svg" height="24" alt="Fedora"></a>
  <a href="#install"><img src="docs/images/distro-nixos.svg" height="24" alt="NixOS"></a>
  <a href="#install"><img src="docs/images/distro-omarchy.svg" height="24" alt="Omarchy"></a>
  <a href="#install"><img src="docs/images/distro-opensuse.svg" height="24" alt="openSUSE"></a>
  <a href="#install"><img src="docs/images/distro-ubuntu.svg" height="24" alt="Ubuntu"></a>
</p>

<p align="center">
  <a href="#install">Install</a> |
  <a href="#views-and-quick-look">Views</a> |
  <a href="#desktop-and-appearance">Desktop</a> |
  <a href="#performance">Performance</a> |
  <a href="#keyboard">Keyboard</a> |
  <a href="#build">Build</a> |
  <a href="docs/README.md">Docs</a> |
  <a href="https://github.com/thisisgm/flea/releases">Releases</a>
</p>

<p align="center">
  <img src="docs/images/release-0.4.0-themes.gif" alt="Flea cycling through dark Omarchy themes at different transparencies, with a photo in the preview column">
</p>

- **Four views.** List, columns, grid, and dual pane, with tabs and natural sorting.
- **Quick Look.** `Space` previews images, PDFs, text, media, archives, and 3D models (STL, OBJ, 3MF, glTF, GLB).
- **File operations.** Copy, move, rename, bulk rename, trash, compress, and extract, with undo.
- **Tags and search.** Seven theme-colored tags, searchable with `tag:red`, and ranked filename and content search as you type.
- **Network and sharing.** SMB, SFTP, FTPS, WebDAV, NFS, Dropbox, Google Drive (plugin), Taildrop, AirDrop, and LocalSend.
- **Devices and disk images.** USB and encrypted drives, phones, and cameras in the sidebar; flash and byte-verify ISO or IMG files to USB.
- **Desktop integration.** Default file manager, "Show in folder", XDG portal Open/Save dialogs, and the Omarchy bar shelf.
- **Plugins and custom icons.** Extend file menus, folder actions, sidebar places, send targets, and custom folder/file icon packs ([PLUGINS.md](PLUGINS.md)).
- **Terminal interface.** `flea --tui` runs Flea in a terminal.
- **Your settings.** 50 languages, Omarchy/KDE/GTK/portal theme following, configurable menus, and Default, Vim, Mac, or Windows keys.

## Install

### Standalone Linux installer (Arch, Fedora, openSUSE, Ubuntu, and more)

Install the latest stable release on `x86_64` or `aarch64` Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash
```

To track nightly builds instead, pass `--nightly`:

```bash
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash -s -- --nightly
```

### Omarchy

Flea ships in the [Omarchy](https://omarchy.org) Package Repository. Install it and make it your
default file manager, file chooser, and `Super+Shift+F` app:

```bash
omarchy pkg add flea && flea --default
```

Run `flea --default` from a terminal in your desktop session so file dialogs switch immediately.
`flea --default off` or Settings > About undoes it. Updates arrive with `omarchy update`.

### mise

Install the standalone binaries directly through [mise](https://mise.jdx.dev) (binary-only; does not
install desktop entries, icons, or the XDG portal file chooser):

```bash
mise use -g github:thisisgm/flea
```

### NixOS

Run or install from the Nix flake on NixOS:

```bash
nix run github:thisisgm/flea
```

<details>
<summary>File chooser only, AUR migration, source build, and removal</summary>

Use Flea for portal Open/Save dialogs without changing your default file manager:

```bash
flea --picker
```

Moving from an older AUR `flea-bin` or `flea-git` install on Omarchy? Run `sudo pacman -S flea` and
answer `y` when pacman asks whether to remove it.

To test unreleased changes from `main`, [build Flea from source](#build).

Before removing Flea, undo its desktop integration, then drop the package or run `--uninstall`:

```bash
flea --default off
omarchy pkg drop flea
# Or for standalone install.sh installs:
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash -s -- --uninstall
```

See [docs/install.md](docs/install.md) for dependencies, Nix flake outputs, desktop integration, and removal details.

</details>

## Views and Quick Look

**List** for details, **grid** for photos and clips, **columns** for browsing with a preview, and
**dual pane** (`Ctrl+4`) for two folders side by side. Flea can remember the view for each folder.

<p align="center">
  <img src="docs/images/grid.png" width="49%" alt="Grid view with image and video thumbnails">
  <img src="docs/images/columns.png" width="49%" alt="Columns view with the preview column and file details">
</p>

`Space` opens Quick Look in any view.

<p align="center">
  <img src="docs/images/pdf.png" alt="PDF preview with page navigation">
</p>

## Desktop and appearance

**The shelf** in the Omarchy bar holds files sent from any menu so you can drag them into other apps
or pin the ones you reuse; turn it on in Settings > Plugins > Shelf ([shelf guide](shelf/README.md)).
Flea follows Omarchy's theme and window transparency, and supports custom background opacity, desktop
color fallbacks (0.5.0+), and drag modifiers ([appearance and desktop guide](docs/appearance.md)).

<p align="center">
  <img src="docs/images/shelf.png" alt="The Omarchy bar shelf open over Flea, with thumbnails, pins, and recent recordings">
</p>

## Performance

Medians measured 2026-12-18 on Flea 0.5.2 (`a5a86ae5`, Rust 1.100.1). Flea leads all speed and
memory metrics on 100,000 files and 1,000,000-file search, and records the lowest first-window
time, PSS, and CPU on 2,000 media files (settle times are observed but not ranked across the
15.29x shared-cache thumbnail spread).

### 100,000 files

Empty files on btrfs, three fresh runs per app. Flea and Strata use List; the remaining apps use
their installed icon views.

| File manager | Version | First window | Settled | PSS | CPU |
| --- | --- | ---: | ---: | ---: | ---: |
| **Flea** | 0.5.2 | **271 ms** | **1.24 s** | **43.9 MiB** | **0.47 s** |
| Dolphin | 26.08.3 | 685 ms | 5.58 s | 225.0 MiB | 7.70 s |
| Nautilus | 51.2.0 | 662 ms | 6.40 s | 242.2 MiB | 7.18 s |
| Nemo | 6.8.5 | 916 ms | unsettled | 318.7 MiB | 121.86 s |
| PCManFM | 1.4.0 | 463 ms | 34.42 s | 114.7 MiB | 23.65 s |
| Strata | 1.4.0 | 544 ms | 1.27 s | 174.4 MiB | 1.04 s |
| Thunar | 4.20.10 | 557 ms | 19.22 s | 381.9 MiB | 19.24 s |

*First window: time until the compositor registers the window; Settled: time until CPU stays quiet
for 500 ms; PSS: peak Proportional Set Size of the window process plus its helper and backend
processes; CPU: control-group CPU time until settled, helpers included.*

### 2,000 media files

1,800 thumbnailable media files and 200 text controls on btrfs, three fresh runs per app with
thumbnail caches cleared before every sample. Flea and Strata use List view (viewport-scoped
thumbnails); the remaining apps use their installed icon views and decode different thumbnail
counts (`Thumbs`).

| File manager | Version | First window | Settled | PSS | CPU | Thumbs |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| **Flea** | 0.5.2 | **292 ms** | 1.60 s | **42.3 MiB** | **4.77 s** | 42 |
| Dolphin | 26.08.3 | 679 ms | 15.14 s | 106.1 MiB | 72.74 s | 642 |
| Nautilus | 51.2.0 | 671 ms | 7.88 s | 114.6 MiB | 37.53 s | 205 |
| Nemo | 6.8.5 | 891 ms | 4.06 s | 61.0 MiB | 9.68 s | 60 |
| PCManFM *(unranked)* | 1.4.0 | 442 ms | unsettled | 44.0 MiB | 152.85 s | 677 |
| Strata | 1.4.0 | 506 ms | 3.69 s | 92.8 MiB | 9.21 s | 53 |
| Thunar | 4.20.10 | 544 ms | 14.07 s | 104.2 MiB | 22.52 s | 221 |

*`Thumbs`: median files written to the shared thumbnail cache before settling (in-process image
thumbnails not written to the shared cache are not counted; Nemo decoded still images only, and
Dolphin, Nautilus, Thunar, and PCManFM decoded offscreen entries beyond the initial viewport).
Settle times are observed and not ranked against each other because ranked thumbnail counts span
42 to 642 (15.29x, exceeding the 10x comparison limit in [Field method](docs/benchmarks.md)).*

### Search across one million files

Thirty measured runs per engine (plus 5 + 5 noise rounds) on a separate machine, timed from the
backend search request to its first results (process start and initial listing excluded), against
standalone file-search tools. Flea and `noahdunnagan/fsearch` both place all five test targets at
rank 1; on the benchmark's mixed typed-first rank-1 score across 99 prefixes, Flea (44.4%, up
from 39.4% in 0.4.0) trails `fff` (56.6%) and `noahdunnagan/fsearch` (48.5%) and leads `FSearch`
(29.3%), while leading on file rank-1 (83.8%) and target-in-head (87.9%)
([details](docs/bench/0.5.2-20261218.md#method-and-scope)).

| Search engine | Version | First result | Full index | Backend PSS after indexing |
| --- | --- | ---: | ---: | ---: |
| **Flea** | 0.5.2 | **42.1 ms** | **311 ms** | **68.9 MiB** |
| [noahdunnagan/fsearch](https://github.com/noahdunnagan/fsearch) | 0.2.2 | 1012 ms | 1021 ms | 134.6 MiB |
| [fff](https://github.com/dmtrKovalenko/fff) | 0.9.6 | 2106 ms | 1963 ms | 225.6 MiB |
| [FSearch](https://github.com/cboxdoerfer/fsearch) | 0.3.2 | 3626 ms | 3609 ms | 159.3 MiB |

*`noahdunnagan/fsearch` (`nd` in the CSVs, source `4bc11cef`) is a macOS tool whose core search
library was driven on Linux.*

[Data, ranges, and exact builds](docs/bench/0.5.2-20261218.md) | [Version format](docs/bench/0.5.2-20261218.md#readme-version-format) | [Field method](docs/benchmarks.md)

## Keyboard

Default preset keys in the GUI window. Press `?` for the full keymap, or `,` to change settings.

| Action | Keys |
| --- | --- |
| Move / parent / open folder | `j` `k` / `h` / `l` |
| Open with default app | `Enter` |
| Quick Look | `Space` |
| Select / extend selection | `v` / `Shift` + arrows |
| Copy / cut / paste | `y` `x` `p` or `Ctrl+C` `Ctrl+X` `Ctrl+V` |
| Rename / trash | `r` or `F2` / `dd` or `Delete` |
| Undo / redo | `z` / `Ctrl+Shift+Z` |
| Tag selection | `T`, then `1` to `7` |
| New folder | `Ctrl+Shift+N` |
| Search | `f` |
| Filter list | `/` |
| Enter path or jump by name | `:` or `Ctrl+L` |
| List / columns / grid / dual pane | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` / `Ctrl+4` |
| New / close / switch tab | `t` / `w` / `1` to `9` |
| Open terminal / context menu | `Ctrl+T` / `m` |
| Show hidden files | `.` |

Other built-in presets differ from the table above:

- **Vim:** doubles `yy`/`dd`/`pp` for copy, cut, and paste; `D` trashes, `u` undoes, and redo is unbound.
- **Mac:** `Ctrl+T` opens a new tab, `Enter` renames (`Ctrl+Down` or `Right` opens), `Super+C`/`Super+V`/`Super+Z`/`Super+Shift+Z` copy, paste, undo, and redo, and `Ctrl+X` is unbound (`x` cuts).
- **Windows:** `Ctrl+T` opens a new tab, `Ctrl+Shift+1/2/3/4` switch views, `Ctrl+D` trashes, and `Ctrl+Y` redoes.

Customize bindings in `~/.config/flea/keys.toml` (see [PLUGINS.md](PLUGINS.md#custom-keys-and-menu-action-keys)).

## Build

Requires Rust 1.100.1 or later (rustup selects the pinned 1.100.1 in [rust-toolchain.toml](rust-toolchain.toml)),
`git`, `pkgconf`, and the system libraries in [docs/install.md](docs/install.md#dependencies).
Prebuilt standalone releases, the Omarchy package, the Nix flake, and source builds run on Wayland and X11 Linux desktops.

```bash
cargo build --locked --release --workspace
./target/release/flea --gui
```

Pass a folder path to open it, or `--select <path>` to reveal a file. Run `./tests/run-all.sh` for
the headless suites. Query or drive windows from scripts with `flea ipc` and `flea --action`
([docs/ipc.md](docs/ipc.md)).

## More

[Docs](docs/README.md) | [Plugins](PLUGINS.md) | [Contributing](CONTRIBUTING.md) | [Changelog](CHANGELOG.md) | [Security](SECURITY.md)

## Support

If Flea saved you an afternoon, you can [sponsor me on GitHub](https://github.com/sponsors/thisisgm)
or [buy me a coffee](https://buymeacoffee.com/thisisgm).

<p>
  <a href="https://buymeacoffee.com/thisisgm"><img src="https://img.shields.io/badge/Buy_me_a_coffee-FFDD00?style=flat-square&logo=buymeacoffee&logoColor=black" height="20" alt="Buy me a coffee"></a>
  <a href="https://www.greptile.com/?utm_source=oss_badge&utm_medium=readme&utm_campaign=greptile_for_open_source"><img src="https://www.greptile.com/badge.svg" height="20" alt="Greptile: The War on Bugs"></a>
</p>

## License

[MIT](LICENSE). See [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) for bundled and linked dependencies.

- AirDrop plugin: built on [owly](https://github.com/t4t5/owly) by Tristan ([t4t5](https://github.com/t4t5)), MIT, run as a separate process. Without owly, it runs [Omdrop](https://github.com/netmojo-systems/omdrop-plugin) by Brent Kearney ([netmojo](https://github.com/netmojo)), MIT, the same way.
- Icons: [Lucide](https://lucide.dev) path data (ISC) in `crates/flea-gui`.
- Language marks: [simple-icons](https://github.com/simple-icons/simple-icons) geometry (CC0 1.0) in `crates/flea-gui/src/row/marks.rs`; marks remain their owners' trademarks.
- Search normalizer: adapted from [yazi](https://github.com/sxyazi/yazi) (MIT) in `src/backend/findnormalizer.rs`; notice in [docs/licenses/yazi-normalizer-MIT.txt](docs/licenses/yazi-normalizer-MIT.txt).
