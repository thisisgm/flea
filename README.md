<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-lockup-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/hero-lockup-light.svg">
    <img src="docs/images/hero-lockup-light.svg" width="202" height="48" alt="Flea">
  </picture>
</p>

<p align="center">
  <strong>The fastest GUI file manager on Linux.</strong>
</p>

<p align="center">
  <a href="#install">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/images/distros-dark.svg">
      <source media="(prefers-color-scheme: light)" srcset="docs/images/distros-light.svg">
      <img src="docs/images/distros-light.svg" width="336" height="24" alt="Arch Linux, Debian, Fedora, Linux, NixOS, Omarchy, openSUSE, Ubuntu">
    </picture>
  </a>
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

```bash
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash
```

<p align="center">
  <img src="docs/images/release-0.4.0-themes.gif" alt="Flea cycling through dark Omarchy themes at different transparencies, with a photo in the preview column">
</p>

- **Four views.** List, columns, grid, and dual pane, with tabs and natural sorting.
- **Quick Look.** `Space` previews images, PDFs, text, fonts, media, archives, and 3D models (STL, OBJ, 3MF, glTF, GLB).
- **File operations.** Copy, move, rename, bulk rename, and trash with undo; compress and extract archives.
- **Tags and search.** Seven theme-colored tags, searchable with `tag:red`, and ranked filename and content search as you type.
- **Network and sharing.** SMB, SFTP, FTPS, WebDAV, NFS, Dropbox, Google Drive (plugin), Taildrop, AirDrop, and LocalSend.
- **Devices and disk images.** USB and encrypted drives, phones, and cameras in the sidebar; flash and byte-verify ISO or IMG files to USB.
- **Desktop integration.** Default file manager, "Show in folder", XDG portal Open/Save dialogs, and the Omarchy bar shelf.
- **Plugins and custom icons.** Extend file menus, folder actions, sidebar places, send targets, and custom folder/file icon packs ([PLUGINS.md](PLUGINS.md)).
- **Terminal interface.** `flea --tui` runs Flea in a terminal.
- **Your settings.** 50 languages, Omarchy/KDE/GTK/portal theme following, configurable menus, and Default, Vim, Mac, Windows, or Commander keys.

## Install

### Standalone Linux installer (Arch, Debian, Fedora, openSUSE, Ubuntu, and more)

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
`flea --default off` or Settings > About undoes it. The Settings > About encrypted-drive switch
is independent: `flea --udiskie` turns Flea's drive passphrase prompt on and `flea --udiskie off`
turns it off, while `flea --default --no-udiskie` leaves it alone. Updates arrive with
`omarchy update`.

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

Select a `.ttf`, `.otf`, or `.ttc` file to compare fonts in the preview column or Quick Look
without installing them. Outline fonts up to 64 MiB with full printable ASCII coverage show letters,
punctuation, a sample sentence and syntax-highlighted code. The code expands from one line to
three or nine rows as the preview grows. Examples start with Markdown, cycle every three seconds and stay still
with reduced motion. On Omarchy, the code uses the terminal size set by the shell’s
text-size setting. Other fonts show samples chosen from the characters they support.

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

Medians measured 2026-12-24 on Flea 0.6.0 (`8fa6f737`, Rust 1.100.1). Flea leads all speed and
memory metrics on 100,000 files and 1,000,000-file search, and records the lowest first-window
time, PSS, and CPU among ranked apps on 2,000 media files (settle times are observed but not
ranked across the 15.29x shared-cache thumbnail spread).

### 100,000 files

Empty files on btrfs, three fresh runs per app. Flea, Strata, and Folio use List; the remaining
apps use their installed icon views.

| File manager | Version | First window | Settled | PSS | CPU |
| --- | --- | ---: | ---: | ---: | ---: |
| **Flea** | 0.6.0 | **182 ms** | **376 ms** | **40.1 MiB** | **0.45 s** |
| Dolphin | 26.08.3 | 613 ms | 5.47 s | 207.1 MiB | 7.71 s |
| Folio | 0.8.7 | 720 ms | 2.68 s | 232.5 MiB | 2.16 s |
| Nautilus | 51.2.0 | 629 ms | 6.26 s | 238.5 MiB | 7.06 s |
| Nemo | 6.8.5 | 886 ms | 20.25 s | 465.7 MiB | 23.45 s |
| PCManFM | 1.4.0 | 448 ms | 33.91 s | 109.2 MiB | 23.37 s |
| Strata | 1.5.1 | 275 ms | 1.06 s | 156.4 MiB | 1.12 s |
| Thunar | 4.20.10 | 583 ms | 19.21 s | 373.2 MiB | 19.32 s |

*First window: time until the compositor registers the window; Settled: time to the last CPU tick
before CPU stays quiet for 500 ms (120 s timeout); PSS: peak Proportional Set Size of the window
process plus its helper and backend processes; CPU: control-group CPU time until settled or
timeout, helpers included.*

### 2,000 media files

1,800 thumbnailable media files and 200 text controls on btrfs, three fresh runs per app with
thumbnail caches cleared before every sample. Flea and Strata use List view (viewport-scoped
thumbnails); Folio uses Grid view and the remaining apps use their installed icon views, decoding
different thumbnail counts (`Thumbs`).

| File manager | Version | First window | Settled | PSS | CPU | Thumbs |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| **Flea** | 0.6.0 | **149 ms** | 1.29 s | **39.4 MiB** | **5.82 s** | 42 |
| Dolphin | 26.08.3 | 630 ms | 15.08 s | 97.5 MiB | 73.48 s | 642 |
| Folio | 0.8.7 | 640 ms | 5.16 s | 122.4 MiB | 23.68 s | 105 |
| Nautilus | 51.2.0 | 669 ms | 7.94 s | 110.4 MiB | 37.35 s | 205 |
| Nemo | 6.8.5 | 947 ms | 3.89 s | 54.2 MiB | 9.24 s | 60 |
| PCManFM *(unranked)* | 1.4.0 | 433 ms | unsettled | 38.1 MiB | 152.04 s | 676 |
| Strata | 1.5.1 | 261 ms | 3.19 s | 67.5 MiB | 8.48 s | 53 |
| Thunar | 4.20.10 | 533 ms | 14.17 s | 95.1 MiB | 22.22 s | 221 |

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
([details](docs/bench/0.6.0-20261224.md#method-and-scope)).

| Search engine | Version | First result | Full index | Backend PSS after indexing |
| --- | --- | ---: | ---: | ---: |
| **Flea** | 0.6.0 | **41.9 ms** | **312 ms** | **68.6 MiB** |
| [noahdunnagan/fsearch](https://github.com/noahdunnagan/fsearch) | 0.2.2 | 1023 ms | 1028 ms | 130.7 MiB |
| [fff](https://github.com/dmtrKovalenko/fff) | 0.12.1 | 2181 ms | 2024 ms | 217.5 MiB |
| [FSearch](https://github.com/cboxdoerfer/fsearch) | 0.3.3 | 4067 ms | 4073 ms | 165.9 MiB |

*`noahdunnagan/fsearch` (`nd` in the CSVs, source `4bc11cef`) is a macOS tool whose core search
library was driven on Linux.*

[Data, ranges, and exact builds](docs/bench/0.6.0-20261224.md) | [Version format](docs/bench/0.6.0-20261224.md#readme-version-format) | [Field method](docs/benchmarks.md)

## Keyboard

Default preset keys in the GUI window. Press `?` for the full keymap, or `,` to change settings.

| Action | Keys |
| --- | --- |
| Move / parent / open folder | `j` `k` / `h` / `l` |
| Open with default app | `Enter` |
| Quick Look | `Space` |
| Show or hide Quick Look info | `i` while Quick Look is open |
| Previous or next file in ordinary Quick Look previews | `Left` / `Right` |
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

PDF, media, and 3D previews keep their page, playback, and orbit controls.
In terminal Quick Look, use `Up`, `Down`, `k`, `j`, or the wheel to scroll text, and
`Space` to activate the focused PDF control or play and pause media. `Esc` closes Quick Look.

Other built-in presets differ from the table above:

- **Vim:** doubles `yy`/`dd`/`pp` for copy, cut, and paste; `D` trashes, `u` undoes, and `Ctrl+Shift+Z` redoes.
- **Mac:** `Ctrl+T` opens a new tab, `Enter` renames (`Ctrl+Down` or `Right` opens), `Super+C`/`Super+V`/`Super+Z`/`Super+Shift+Z` copy, paste, undo, and redo, and `Ctrl+X` is unbound (`x` cuts).
- **Windows:** `Ctrl+T` opens a new tab, `Ctrl+Shift+1/2/3/4` switch views, `Ctrl+D` trashes, and `Ctrl+Y` redoes.
- **Commander:** Default keys plus `F5` (copy to other pane), `F6` (move to other pane), `F7` (new folder), and `F8` (trash). In the Dual pane, `Alt+Left` and `Alt+Right` focus the left and right list, and `Ctrl+Left` or `Ctrl+Right` opens this folder in the other pane; `Ctrl+R` reloads.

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

CI and sandboxes provided by [instabox.sh](https://go.instabox.sh/gm).

<p>
  <a href="https://buymeacoffee.com/thisisgm"><img src="https://img.shields.io/badge/Buy_me_a_coffee-FFDD00?style=flat-square&logo=buymeacoffee&logoColor=black" height="20" alt="Buy me a coffee"></a>
  <a href="https://www.greptile.com/?utm_source=oss_badge&utm_medium=readme&utm_campaign=greptile_for_open_source"><img src="https://www.greptile.com/badge.svg" height="20" alt="Greptile: The War on Bugs"></a>
</p>

## License

[MIT](LICENSE). See [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) for bundled and linked dependencies.

- AirDrop plugin ships with `flea-airdrop` and the `flea-airdropd` radio service. Built on [owly](https://github.com/t4t5/owly) by Tristan and [Omdrop](https://github.com/netmojo-systems/omdrop-plugin) by Brent Kearney, both MIT. See [AirDrop setup](docs/install.md#airdrop).
- Icons: [Lucide](https://lucide.dev) path data (ISC) in `crates/flea-gui`.
- Language marks: [simple-icons](https://github.com/simple-icons/simple-icons) geometry (CC0 1.0) in `crates/flea-gui/src/row/marks.rs`; marks remain their owners' trademarks.
- Search normalizer: adapted from [yazi](https://github.com/sxyazi/yazi) (MIT) in `src/backend/findnormalizer.rs`; notice in [docs/licenses/yazi-normalizer-MIT.txt](docs/licenses/yazi-normalizer-MIT.txt).
