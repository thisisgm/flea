# Flea 0.5.0

Flea 0.5.0 is the all-distro Linux release: standalone relocatable installs and cross-desktop
theming without requiring Omarchy, an upgrade to `gpui-omarchy v0.3.0`, resizable preview panes in
both List and Grid views, document preview text selection, searchable Settings with a header search
toggle, a full search overhaul, and major reductions in idle RAM, idle wakeups, and scroll CPU
compared to 0.4.3.

## Benchmarks

Runs 1 and 2 were measured on bare-metal Linux (Intel Core i7-8700T, Intel UHD Graphics 630,
Hyprland on 2560x1440 at 120 Hz, `opt-level = 3`, `lto = true`, `codegen-units = 1`). Run 3 was
measured on a separate Linux builder:

### Compared to 0.4.3

| Metric | Baseline | Measured | Change | Scope |
| --- | --- | --- | --- | --- |
| Grid idle RAM (250 images, 3s settled) | 142.6 MiB gui / 158.1 MiB tree | 52.5 MiB gui / 70.3 MiB tree | -63.2% gui / -55.5% tree | `flea-gui` PSS and full process tree (`2946657bef` vs `aa2bda5365`) |
| List idle RAM (250 images, 3s settled) | 97.5 MiB gui / 118.6 MiB tree | 50.6 MiB gui / 68.6 MiB tree | -48.1% gui / -42.2% tree | `flea-gui` PSS and full process tree (`2946657bef` vs `aa2bda5365`) |
| Idle wakeups (10s / 30s settled) | 23.0 Hz gui (0.30% CPU) | 0.70 Hz gui (0.00 Hz backend, 0.00% CPU) | -97.0% gui (0 periodic app polls) | All threads (`2946657bef` vs `197cfa4b2b`) |
| Grid scroll CPU (250 images) | 117.7 ms/f gui / 133.9 ms/f tree | 19.2 ms/f gui / 25.7 ms/f tree | -83.7% gui / -80.8% tree (5.2x faster) | `flea-gui` and full process tree incl. sandboxed workers (`2946657bef` vs `aa2bda5365`) |
| Grid scroll heap churn (250 images) | 14.88 MB/frame | 3.11 MB/frame | -79.1% (4.8x less churn) | `flea-gui` allocator (`2946657bef` vs `aa2bda5365`) |
| List scroll CPU and allocs (100k files) | 7.00 ms/f tree, 5,852 allocs/f | 5.85 ms/f tree, 3,026 allocs/f | -16.4% tree CPU, -48.3% allocs/f | Full process tree CPU + `flea-gui` allocs (`2946657bef` vs `aa2bda5365`) |
| Launch to interactive (250 images) | 146.8 ms warm med / 215.1 ms warm p95 / 314.1 ms cold p95 | 149.4 ms warm med / 156.2 ms warm p95 / 235.3 ms cold p95 | +2.6 ms warm med / -58.9 ms warm p95 / -78.8 ms cold p95 | Whole launch to `total==250` (`2946657bef` vs `aa2bda5365`) |

### Within 0.5.0 development (post-0.4.3 baselines)

| Metric | Baseline | Measured | Change | Scope |
| --- | --- | --- | --- | --- |
| 10k scroll presentation pacing | p99 16.68 ms (`a23dc51be6`) | p50 16.67 ms / p99 16.67 ms | Steady 60 Hz (2-vblank) drive cadence | `wp_presentation_feedback`, 296 frames (`a23dc51be6` vs `197cfa4b2b`) |
| 90-step floating live resize | p50 33.44 ms (`a23dc51be6`) | p50 25.15 ms | -24.8% p50, 0 blank/flicker frames | `ext-image-copy-capture-v1`, 115 frames (`a23dc51be6` vs `197cfa4b2b`) |
| Large-tree search walk (400k files) | 65.76 ms wall / 50 ms user CPU | 56.13 ms wall / 35 ms user CPU | -14.6% wall / -30% user CPU (-40% on 300k) | Separate Linux builder, backend walk, 4 threads, 16 AB/BA pairs (`2f4d6e63f` vs first `#639` candidate `7e7b02ef79`, landed as `57c3650d5f`) |

### Benchmark methodology and scope

- **Run 1 (`v0.4.3` `2946657bef` vs `aa2bda5365`, 2026-12-13):**
  - *Idle RAM:* 250 real images (200 JPEG + 50 PNG), launch -> 2.5s settle -> 35 wheel clicks -> 2.5s settle -> Quick Look open/close -> 3s settle, reading `/proc/<pid>/smaps_rollup` for both `flea-gui` and the full process tree (`flea-gui` + `flea` backend + workers); i915 DRM stayed at 141.8 MiB (Grid) and 101.2 MiB (List).
  - *Scroll CPU:* `perf stat -e task-clock:u,cycles:u,instructions:u` + `/proc/<pid>/stat` across 45x3 Grid (31 vs 30 `wl_surface.commit()` frames) and 60x3 List 100k (50 vs 53 frames) wheel steps, reporting both `flea-gui` alone and the full process tree including sandboxed thumbnail workers (`Grid` cycles/frame `250.0M -> 29.8M`, `List` instructions/frame `-26.1%`).
  - *Scroll heap churn:* `LD_PRELOAD` C11 allocator interposer scoped to `flea-gui` over the same scroll pass (34 vs 36 Grid frames; 55 vs 54 List frames, `1.66 -> 1.32 MB/frame`).
  - *Launch to interactive:* `flea --gui` on 250 images with isolated XDG dirs polling IPC until `total==250` and `rowAt(0)` ready (n=6 warm dropping launch 1, warm median `146.8 -> 149.4 ms`; n=5 cold-proxy fresh XDG, median `233.3 -> 220.6 ms`).
- **Run 2 (GPUI 0.3.0 hardening `a23dc51be6` vs `197cfa4b2b`, 2026-12-15):**
  - *Idle wakeups:* 30s settled idle across all threads in `/proc/<pid>/task/*/status` (focused List, focused Grid, unfocused scratchpad). `flea-gui` dropped from `3.33 Hz` (`a23dc51be6`) and `23.0 Hz` (`v0.4.3`, 10s idle, `982.6 syscalls/s` with continuous `lsblk`/`gio mount` spawns) to `0.70 Hz` (20 Hyprland 1.5s ANR pings + 1 one-shot timer in 30s), `0.00 Hz` backend, `0` app-initiated periodic wakeups, and `0.00%` idle CPU.
  - *Scroll pacing:* `FLEA_GPU_REPORT=1` (`wp_presentation_feedback`) on a 10k-file folder scrolled 15,000 px over 5s (296 presented frames at 2-vblank / 60 Hz drive cadence, `p50=16.67 ms`, `p95=16.67 ms`, `p99=16.67 ms`).
  - *Live resize:* 90-step floating resize (`900x650 -> 1560x1010 -> 1020x710`) captured via `ext-image-copy-capture-v1` (115 changed frames, `p50=33.44 -> 25.15 ms`, `0` blank or flicker frames).
- **Run 3 (Search parallel walk `#639`, separate Linux builder, `2f4d6e63f` vs first `#639` candidate `7e7b02ef79`, landed as `57c3650d5f`):**
  - Backend-only local search walk (4 walk threads, 16 interleaved AB/BA pairs per tree): 400k files / 2,220 dirs median wall `65.76 -> 56.13 ms` (-14.64%, 14/16 wins, user CPU `50 -> 35 ms`); 300k files / 6,630 dirs median wall `56.62 -> 49.76 ms` (-12.11%, 13/16 wins, user CPU `50 -> 30 ms`).

## All-distro Linux and packaging

- Install Flea across Linux distributions with standalone relocatable bundles and `packaging/install.sh`, supporting both stable and nightly release channels on `x86_64` and `aarch64` (#635, #641, #643, #647, #677).
- Follow Omarchy, custom `~/.config/flea/colors.toml`, KDE, GTK, and XDG desktop portal colors across both GUI and TUI (#557), with standalone GTK, locale, icon, and runtime fallbacks when Omarchy is absent (#541, #649).
- Ship AppStream metainfo (`com.thisisgm.flea.metainfo.xml`) and make `omarchy` an optional dependency (#492, #645, @sette7blo).
- Support X11 file and text clipboard copies alongside Wayland (#561).

## Engine, performance, and memory

- Upgraded `flea-gui` to `gpui-omarchy v0.3.0` (#610, #662, #673), cached static shell chrome, list row paint, captions, and measured row text layouts (#621, #636, #661, #666), paced scroll and motion on the frame clock (#668), and bound cached view state to its frame ID while refreshing shared shell slots on tab, rail, and chrome changes to prevent stale view-cache reuse panics (#685).
- Bounded grid picture memory, paced grid thumbnails with packed BGRA tmpfs handoff, added a persistent sandboxed `forkjail` image worker, decoded slot-sized list thumbnails, started preview picture workers on demand, and vectorized Quick Look reduction (#615, #618, #623, #625, #661, #663, #667).
- Replaced periodic idle polling with event-driven inotify watchers, in-process Trash monitoring, direct Hyprland socket IPC, idle plugin checks, and blocking TUI waits (#563, #626, #628, #634, #659, #674, #676).
- Accelerated large-folder scans, `statx`, sorting, arena trimming, startup overlap, one-pass streaming protocol JSON decoding, Markdown layer painting, and allocator trimming (#559, #565, #566, #568, #619, #632).

## Search overhaul

- Parallelized contents search with bounded ripgrep worker threads (`-j`, up to 4 threads), delivering 2.06x to 2.21x faster median wall time with byte-identical ranked hits.
- Added packed 64-name columnar character bitmaps for exact, subsequence, and typo prefiltering, cutting 1M exact and no-match p50 latency by 16% to 31% (#609).
- Compacted search index rows to 8 bytes and dropped settled name and directory hash tables after crawl completion (#627), while shrinking hit buffers and reclaiming close-time allocator heap (-25 MiB 1M peak RSS, -13.2 MiB after-close PSS).
- Allowed search to return matches after indexing 100,001 entries; on a warm one-million-entry tree with 4 CPUs, the first nonempty backend reply took a median 36.4 ms, down from 164.7 ms.
- Prepared walk hashes, bitmasks, and batch dedup off lock on walk workers (separate Linux builder, first `#639` candidate `7e7b02ef79` landed as `57c3650d5f`: -14.6% wall and -30% user CPU on 400k files), visited selective basename postings (#616), reused query candidates across edits and backspaces (#611), reused sorted folder listings across search close (#612), reused query workers (#597), batched directory watches (#571), and skipped broad candidate gathering (#569).
- Improved typed query ranking to prioritize literal filenames and prefixes over split terms (#573), scored walks incrementally while skipping pseudo and idle-autofs mounts (#510, #542, @Alpakinator), and allowed copying a search result's path while typing (#473, #528, @NicolasDorier).

## Views, previews, and interactions

- Added optional resizable preview panes in both List view (#658) and Grid view (`preview.grid`, sharing the saved divider width with a distinct `preview-grid` Settings icon, #684), filled missing glass backdrops across List preview, non-Ready Grid states, empty search, and Columns remainders, and refined the preview toggle icon and separator (#680).
- Enabled text selection across document previews (#657), clamped address-bar double-click word selection to valid UTF-8 boundaries (#685), added line-height wheel scrolling in text, code, Compare, and Markdown previews without loading-icon flicker (#488, #525, #540, #556, @atomicol, @peracchi), and honored EXIF orientation before stripping metadata in image conversion (#543).
- Scoped copy, cut, carry, and copy-path hotkeys to filter-visible selected rows in filtered listings (#678, #681, @muellan).
- Unified context and popup menu pointer hover parity regardless of Highlight on hover (#652, #677), selected unmarked rows on press (#506, #558, @MDrueke), honored per-folder `.hidden` files (#491, #549, @ahmedsrea), shaded hidden filenames (#500, #564, @filip-spaldon), and aligned the Trash Name column header above row icons (#586, @filip-spaldon).
- In Columns, Active and Child folders follow the configured open mode (in double-click mode, one click selects and peeks, and two enter; Parent folders become Active on release), track widths and the divider stay fixed, and empty/no-match notices stay inside Active without layout jumps (#651). Kept Size-sorted order and selection atomic (#660), Quick Look stepping atomic with compact cards (#653), pane recovery and view transitions atomic (#654), and 100k scrolling smooth with isolated metadata probes (#655).
- Improved translucent glass contrast, lifted listing icons and folder chevrons, followed the Omarchy 4.6 Glassy opacity rule (#574, #602, #606, #650), painted marked rows with the theme selection fill (#669), aligned toolbar and status bar heights to 30 px (#629), restored scroll after keypress and improved picker contrast (#675), and exposed viewport controls to screen readers (#608, #614).
- Allowed browsing beside a running Jobs card (#398, #496, #501, #554, @MISTERNEGATIVE21, @lbssousa, @kill74) and preserved list scroll position at scrolloff edges (#489, #550, @atomicol).

## Settings, plugins, and automation

- Fixed Settings search typing immediately after `/` or clear, prevented shell and Plugins focus from stealing search input, and added a scaled clickable search toggle icon in the Settings header (#682).
- Wired all Settings controls, live updates, and plugin settings parity (#679).
- Added `replaces` and `action = "none"` in `keys.toml` to override or unbind built-in chords, plus the Yazi key preset (#426, #430, #539, @muellan, @Akuyumu).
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
