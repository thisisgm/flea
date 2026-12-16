<p align="center">
  <img src="docs/images/icon.svg" width="72" height="72" alt="Flea">
</p>

<h1 align="center">Flea</h1>

<p align="center">
  <strong>The fastest GUI file manager on Omarchy.</strong>
</p>

<p align="center">
  <a href="https://github.com/tcballard/omarchy-badges"><img src="https://raw.githubusercontent.com/tcballard/omarchy-badges/85f859029e236e784e7b05ada6dbe73506d07a91/badges/v1/built-for-omarchy.svg" alt="Built for Omarchy"></a>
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
- **Quick Look.** `Space` previews images, PDFs, text, media, archives, and 3D models.
- **File operations.** Copy, move, rename, bulk rename, trash, compress, and extract, with undo.
- **Tags and search.** Seven theme-colored tags, searchable with `tag:red`, and ranked search as you type.
- **Network and sharing.** SMB, SFTP, FTPS, WebDAV, NFS, Dropbox, Taildrop, AirDrop, and LocalSend.
- **Devices and disk images.** USB and encrypted drives, phones, and cameras in the sidebar; flash and byte-verify ISO or IMG files to USB.
- **Desktop integration.** Default file manager, "Show in folder", Open/Save dialogs, and the Omarchy bar shelf.
- **Plugins.** Extend file menus, folder actions, and send targets ([PLUGINS.md](PLUGINS.md)).
- **Terminal interface.** `flea --tui` runs Flea in a terminal.
- **Your settings.** 50 languages, Omarchy themes and text sizes, configurable menus, and Default, Vim, Mac, or Windows keys.

## Install

Flea ships in the [Omarchy](https://omarchy.org) Package Repository. Install it and make it your
default file manager, file chooser, and `Super+Shift+F` app:

```bash
omarchy pkg add flea && flea --default
```

Run `flea --default` from a terminal in your desktop session so file dialogs switch immediately.
`flea --default off` or Settings > About undoes it. Run only `omarchy pkg add flea` to try it
without changing defaults. Updates arrive with `omarchy update`.

<details>
<summary>File chooser only, AUR migration, source build, and removal</summary>

Use Flea for portal Open/Save dialogs without changing your default file manager:

```bash
flea --picker
```

Moving from an older AUR `flea-bin` or `flea-git` install? Run `sudo pacman -S flea` and answer `y`
when pacman asks whether to remove it.

To test unreleased changes from `main`, [build Flea from source](#build).

Before removing Flea, undo its desktop integration, then drop the package:

```bash
flea --default off
omarchy pkg drop flea
```

See [docs/install.md](docs/install.md) for dependencies, desktop integration, and removal details.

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

Medians measured 2026-11-02 on the 0.4.0 release candidate (`8a7fd82f`).

### 100,000 files

Empty files on btrfs, three runs per app. Flea and Strata use List; the remaining apps use their
installed icon views. Flea's runs are fresh; all six compared apps reuse an earlier matched run.

| File manager | Version | First window | Settled | PSS | CPU |
| --- | --- | ---: | ---: | ---: | ---: |
| **Flea** | 0.4.0 | 319 ms | 0.75 s | 63.0 MiB | 0.53 s |
| Dolphin | 26.08.2 | 791 ms | 5.25 s | 235.1 MiB | 8.18 s |
| Nautilus | 51.1.0 | 931 ms | 20.33 s | 337.2 MiB | 21.67 s |
| Nemo | 6.6.4 | 928 ms | 22.61 s | 479.3 MiB | 26.03 s |
| PCManFM | 1.4.0 | 479 ms | 35.29 s | 124.4 MiB | 24.25 s |
| Strata | 1.1.1 | 835 ms | 1.80 s | 159.1 MiB | 1.83 s |
| Thunar | 4.20.10 | 601 ms | 19.71 s | 394.9 MiB | 19.82 s |

*First window: time until the compositor registers the window; Settled: time until CPU stays quiet
for 500 ms; PSS: peak Proportional Set Size of the window process plus its helper and backend
processes; CPU: control-group CPU time until settled, helpers included.*

### Search across one million files

Thirty runs per engine on a separate machine, timed from the backend search request to its first
results (process start and initial listing excluded), against standalone file-search tools. Flea
and `noahdunnagan/fsearch` both place all five test targets at rank 1; on the benchmark's combined
quality score, Flea (39.4%) trails it (48.5%) and `fff` (56.6%)
([details](docs/bench/0.4.0-20261102.md#method-and-scope)).

| Search engine | Version | First result | Backend PSS after indexing |
| --- | --- | ---: | ---: |
| **Flea** | 0.4.0 | 166 ms | 75.7 MiB |
| [noahdunnagan/fsearch](https://github.com/noahdunnagan/fsearch) | 0.2.1 | 1617 ms | 145.6 MiB |
| [fff](https://github.com/dmtrKovalenko/fff) | 0.11.1 | 3172 ms | 221.2 MiB |
| [FSearch](https://github.com/cboxdoerfer/fsearch) | 0.3.0 | 4938 ms | 157.0 MiB |

*`noahdunnagan/fsearch` (`nd` in the CSVs, source `88e63fdf`) is a macOS tool whose core search
library was driven on Linux.*

<details>
<summary>0.3.12 comparison and media notes</summary>

**Compared with 0.3.12.** Three interleaved cold runs of both builds on one machine, measured from
launch to Hyprland's window-open event, with memory sampled 3 s after map. This is a separate run, so
its first-window times are not directly comparable with the 100,000-file table:

| Metric | 0.4.0 | 0.3.12 |
| --- | ---: | ---: |
| First window | 348 ms | 525 ms |
| GUI + backend PSS | 58.6 MiB | 88.4 MiB |
| Resident GPU memory | 83.4 MiB | 142.7 MiB |

**Media.** 2,000 entries (1,800 media files, 200 text controls). Flea medians across three valid runs
are 326 ms first window, 1.54 s settled, and 4.47 s CPU. Memory had two valid samples
(160.3 to 168.5 MiB), higher than Thunar and Nemo, and incomplete runs from other apps prevent a full
ranking.

</details>

[Data, ranges, and exact builds](docs/bench/0.4.0-20261102.md) | [Version format](docs/bench/0.4.0-20261102.md#readme-version-format) | [Field method](docs/benchmarks.md)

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

Requires Rust 1.99 or later (rustup selects the pinned 1.100.0 in [rust-toolchain.toml](rust-toolchain.toml)),
`git`, `pkgconf`, and the system libraries in [docs/install.md](docs/install.md#dependencies).
Prebuilt packages target Omarchy; source builds also run on other Wayland or X11 Linux desktops.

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
