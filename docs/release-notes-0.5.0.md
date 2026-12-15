# Flea 0.5.0

Flea 0.5.0 is the all-distro Linux release: standalone relocatable installs and cross-desktop
theming without requiring Omarchy, an upgrade to `gpui-omarchy v0.3.0`, a resizable List preview
pane, document preview text selection, searchable Settings with a header search toggle, and major
reductions in idle RAM, idle wakeups, and scroll CPU compared to 0.4.3.

## Benchmarks vs 0.4.3

Measured on bare-metal Linux (Intel Core i7-8700T, Intel UHD Graphics 630, Hyprland 120 Hz):

| Metric | 0.4.3 | 0.5.0 | Change |
| --- | --- | --- | --- |
| Grid idle RAM (`flea-gui` PSS, 250 images) | 142.6 MiB | 52.5 MiB | -63.2% (tree 158.1 -> 70.3 MiB) |
| List idle RAM (`flea-gui` PSS, 250 images) | 97.5 MiB | 50.6 MiB | -48.1% (tree 118.6 -> 68.6 MiB) |
| Idle wakeups (`flea-gui` voluntary switches) | 23.0 Hz (0.30% CPU) | 0.70 Hz (0.00% CPU) | -97% (0.00 Hz backend, 0 periodic app polls) |
| Grid scroll CPU (250 images) | 117.7 ms/frame | 19.2 ms/frame | -83.7% (6.1x faster, 8.4x fewer cycles) |
| Grid scroll heap churn (250 images) | 14.88 MB/frame | 3.11 MB/frame | -79.1% (4.8x less churn) |
| List scroll allocations (100k files) | 5,852 allocs/frame | 3,026 allocs/frame | -48.3% (-26.1% instructions, -16.4% tree CPU) |
| Launch to interactive, warm p95 (250 images) | 215.1 ms | 156.2 ms | -58.9 ms |
| Launch to interactive, cold-proxy p95 (250 images) | 314.1 ms | 235.3 ms | -78.8 ms (median 233.3 -> 220.6 ms) |
| 10k scroll presentation pacing (120 Hz) | - | p50 16.67 ms / p99 16.67 ms | Steady frame clock pacing |
| 90-step floating live resize | p50 33.4 ms | p50 25.1 ms | 0 blank or flicker frames |
| Large-tree search walk (400k files) | 65.8 ms | 56.1 ms | -14.6% wall, -30% user CPU (-40% on 300k) |

## All-distro Linux and packaging

- Install Flea across Linux distributions with standalone relocatable bundles and `packaging/install.sh`, supporting both stable and nightly release channels on `x86_64` and `aarch64` (#635, #641, #643, #647, #677).
- Follow Omarchy, custom `~/.config/flea/colors.toml`, KDE, GTK, and XDG desktop portal colors across both GUI and TUI (#557), with standalone GTK, locale, icon, and runtime fallbacks when Omarchy is absent (#541, #649).
- Ship AppStream metainfo (`com.thisisgm.flea.metainfo.xml`) and make `omarchy` an optional dependency (#492, #645, @sette7blo).
- Support X11 file and text clipboard copies alongside Wayland (#561).

## Engine, performance, and memory

- Upgraded `flea-gui` to `gpui-omarchy v0.3.0` (#610, #662, #673), cached static shell chrome, list row paint, captions, and measured row text layouts (#621, #636, #661, #666), and paced scroll and motion on the frame clock (#668).
- Bounded grid picture memory, paced grid thumbnails with packed BGRA tmpfs handoff, added a persistent sandboxed `forkjail` image worker, decoded slot-sized list thumbnails, started preview picture workers on demand, and vectorized Quick Look reduction (#615, #618, #623, #625, #661, #663, #667).
- Replaced periodic idle polling with event-driven inotify watchers, in-process Trash monitoring, direct Hyprland socket IPC, idle plugin checks, and blocking TUI waits (#563, #626, #628, #634, #659, #674, #676).
- Accelerated large-folder scans, `statx`, sorting, arena trimming, startup overlap, one-pass streaming protocol JSON decoding, Markdown layer painting, and allocator trimming (#559, #565, #566, #568, #619, #632).
- Reworked search with incremental scoring, off-lock walk hashing and masking, reused query workers, columnar name prefiltering, selective basename posting visits, compacted 8-byte search rows, candidate reuse across query edits, batched watches, parallel ripgrep contents search, and skipped pseudo/idle-autofs mounts (#510, #542, #569, #571, #573, #597, #609, #611, #612, #616, #627, #639, @Alpakinator).

## Views, previews, and interactions

- Added an optional resizable preview pane in List view (#658), filled missing glass backdrops across List preview, non-Ready Grid states, empty search, and Columns remainders, and refined the preview toggle icon and separator (#680).
- Enabled text selection across document previews (#657), line-height wheel scrolling in text, code, Compare, and Markdown previews without loading-icon flicker (#488, #525, #540, #556, @atomicol, @peracchi), and EXIF orientation before stripping metadata in image conversion (#543).
- Scoped copy, cut, carry, and copy-path hotkeys to filter-visible selected rows in filtered listings (#678, #681, @muellan).
- Unified context and popup menu pointer hover parity regardless of Highlight on hover (#652, #677), selected unmarked rows on press (#506, #558, @MDrueke), honored per-folder `.hidden` files (#491, #549, @ahmedsrea), shaded hidden filenames (#500, #564, @filip-spaldon), and aligned the Trash Name column header above row icons (#586, @filip-spaldon).
- Made Columns folder clicks and track widths atomic without layout jumps (#651), kept Size-sorted order and selection atomic (#660), kept Quick Look stepping atomic with compact cards (#653), kept pane recovery and view transitions atomic (#654), and kept 100k scrolling smooth with isolated metadata probes (#655).
- Improved translucent glass contrast, lifted listing icons and folder chevrons, followed the Omarchy 4.6 Glassy opacity rule (#574, #602, #606, #650), painted marked rows with the theme selection fill (#669), aligned toolbar and status bar heights to 30 px (#629), restored scroll after keypress and improved picker contrast (#675), and exposed viewport controls to screen readers (#608, #614).
- Allowed browsing beside a running Jobs card (#398, #496, #501, #554, @MISTERNEGATIVE21, @lbssousa, @kill74) and preserved list scroll position at scrolloff edges (#489, #550, @atomicol).

## Settings, search, plugins, and automation

- Fixed Settings search typing immediately after `/` or clear, prevented shell and Plugins focus from stealing search input, and added a scaled clickable search toggle icon in the Settings header (#682).
- Wired all Settings controls, live updates, and plugin settings parity (#679).
- Added `replaces` and `action = "none"` in `keys.toml` to override or unbind built-in chords, plus the Yazi key preset (#426, #430, #539, @muellan, @Akuyumu).
- Allowed copying a search result's path while typing the query (#473, #528, @NicolasDorier).
- Made file picker parent path segments clickable (#354, #446, #485, @dyedfox, @manish0467, @lucaskup), fixed `Ctrl+L` from the save dialog filename field (#503, #527, @NicolasDorier), and confirmed multi-file picker selections on double-click (#570, #577, @MDrueke).
- Let plugins draw send-target marks in file menus (#441, #582, @JaxonWright), scope menu actions to folders (#383, @neuromante), and receive settings updates while idle (#493, #581, @JaxonWright).
- Multiplexed persistent JSON-RPC 2.0 sessions on the window IPC socket with a read-only snapshot and wait surface (#576, #637), and added read-only MCP CLI tools (`flea --mcp`) (#644).

## Drives, mounts, GPU, sharing, and desktop

- Excluded Vulkan drivers for suspended non-display GPUs so new windows and file pickers no longer wake an idle discrete GPU on hybrid laptops (#664, #671, @wmertens).
- Refused compressed BigTIFFs over the decode budget before `glycin-image-rs` aborts (#656, #672, @atsyplenkov).
- Fixed a Grid panic wrapping RTL hover tooltips (#640, #642, @realazizk) and clamped Grid hover tooltips inside the viewport (#665, #670, @Synergy1610).
- Fixed opening non-`image/*` files with a generic image icon (#495, @adameq), replaced Folio cleanly on Omarchy 4.6 via `flea --default` with in-place dock pin swap, themeable icon templates, and `o.rebind` (#429, #601, #624, #631, @rez1-dev).
- Updated LocalSend to discover and send without a terminal and use the LocalSend 1.19 `send` subcommand (#504, #516, #521, #595, @ujo4eva, @aduv0000, @dreevelle), and updated AirDrop to bind sends to the peer MAC, listen on port 8770, and restore Wi-Fi after receiving (#459, #551, #562, @Pixel-Minions).
- Retried refused NTFS mounts read-only, refused FileVault volumes cleanly, and fixed unlock password eye and Backspace handling (#483, #494, #552, #560, @JonathanPitre).
- Uploaded regular files to MTP via `gio copy` (#537, #548, @jvlianodorneles), skipped automounting in row stats (#486, #545, @hachre), preferred filesystem root mounts over bind mounts (#515, #526, #536, @mecamangeg, @JonathanPitre), showed Network in the rail when no shares exist (#529, #555, @zorzysty), and refreshed git status on repository changes (#487, #499, #547, @muellan, @kill74).

## Contributors

Thanks to @adameq, @aduv0000, @ahmedsrea, @Akuyumu, @Alpakinator, @atomicol, @atsyplenkov, @dreevelle, @dyedfox, @filip-spaldon, @hachre, @JaxonWright, @JonathanPitre, @jvlianodorneles, @kill74, @lbssousa, @lucaskup, @manish0467, @MDrueke, @mecamangeg, @MISTERNEGATIVE21, @muellan, @neuromante, @NicolasDorier, @peracchi, @Pixel-Minions, @realazizk, @rez1-dev, @sette7blo, @Synergy1610, @ujo4eva, @wmertens, and @zorzysty.
