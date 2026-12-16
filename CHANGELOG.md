# Changelog

All notable changes to Flea are documented here. Releases before 0.3.8 (`v0.1.0` through `v0.3.7`)
are archived on [GitHub Releases](https://github.com/thisisgm/flea/releases).

## [Unreleased]

## [0.5.0] - 2026-12-15

Flea 0.5.0 expands Flea to run across Linux distributions without requiring Omarchy, upgrades the
GUI runtime to `gpui-omarchy v0.3.0`, adds resizable preview panes to both List and Grid views,
adds preview text selection, searchable Settings with a header search toggle, and a full
search overhaul, and cuts idle RAM, idle wakeups, and scroll CPU sharply against 0.4.3.

### All-distro Linux and packaging

- Install Flea on any Linux distribution using standalone relocatable bundles and `packaging/install.sh`, with stable and nightly release channels for `x86_64` and `aarch64` (#635, #641, #643, #647, #677).
- Follow Omarchy, custom `~/.config/flea/colors.toml`, KDE, GTK, and XDG desktop portal appearance settings across both GUI and TUI (#557), with standalone GTK, locale, icon, and runtime fallbacks when Omarchy is not installed (#541, #649).
- Ship AppStream metainfo (`com.thisisgm.flea.metainfo.xml`) and make `omarchy` an optional dependency (#492, #645, @sette7blo).
- Support X11 file and text clipboard copies alongside Wayland (#561).

### Performance and memory

Runs 1 and 2 were measured on bare-metal Linux (Intel Core i7-8700T, Intel UHD Graphics 630,
Hyprland 120 Hz); Run 3 was measured on a separate Linux builder. See
[release notes benchmark methodology](docs/release-notes-0.5.0.md#benchmark-methodology-and-scope)
for measured commit IDs, commands, sample counts, and process boundaries (including sandboxed
workers).

#### Compared to 0.4.3

| Metric | Baseline | Measured | Change | Scope |
| --- | --- | --- | --- | --- |
| Grid idle RAM (250 images, 3s settled) | 142.6 MiB gui / 158.1 MiB tree | 52.5 MiB gui / 70.3 MiB tree | -63.2% gui / -55.5% tree | `flea-gui` PSS and full process tree (`v0.4.3` vs `aa2bda5365`) |
| List idle RAM (250 images, 3s settled) | 97.5 MiB gui / 118.6 MiB tree | 50.6 MiB gui / 68.6 MiB tree | -48.1% gui / -42.2% tree | `flea-gui` PSS and full process tree (`v0.4.3` vs `aa2bda5365`) |
| Idle wakeups (10s / 30s settled) | 23.0 Hz gui (0.30% CPU) | 0.70 Hz gui (0.00 Hz backend, 0.00% CPU) | -97.0% gui (0 periodic app polls) | All threads (`v0.4.3` vs `197cfa4b2b`) |
| Grid scroll CPU (250 images) | 117.7 ms/f gui / 133.9 ms/f tree | 19.2 ms/f gui / 25.7 ms/f tree | -83.7% gui / -80.8% tree (5.2x faster) | `flea-gui` and full process tree incl. sandboxed workers (`v0.4.3` vs `aa2bda5365`) |
| Grid scroll heap churn (250 images) | 14.88 MB/frame | 3.11 MB/frame | -79.1% (4.8x less churn) | `flea-gui` allocator (`v0.4.3` vs `aa2bda5365`) |
| List scroll CPU and allocs (100k files) | 7.00 ms/f tree, 5,852 allocs/f | 5.85 ms/f tree, 3,026 allocs/f | -16.4% tree CPU, -48.3% allocs/f | Full process tree CPU + `flea-gui` allocs (`v0.4.3` vs `aa2bda5365`) |
| Launch to interactive (250 images) | 146.8 ms warm med / 215.1 ms warm p95 / 314.1 ms cold p95 | 149.4 ms warm med / 156.2 ms warm p95 / 235.3 ms cold p95 | +2.6 ms warm med / -58.9 ms warm p95 / -78.8 ms cold p95 | Whole launch to `total==250` (`v0.4.3` vs `aa2bda5365`) |

#### Within 0.5.0 development (post-0.4.3 baselines)

| Metric | Baseline | Measured | Change | Scope |
| --- | --- | --- | --- | --- |
| 10k scroll presentation pacing | p99 16.68 ms (`a23dc51be6`) | p50 16.67 ms / p99 16.67 ms | Steady 60 Hz (2-vblank) drive cadence | `wp_presentation_feedback`, 296 frames (`a23dc51be6` vs `197cfa4b2b`) |
| 90-step floating live resize | p50 33.44 ms (`a23dc51be6`) | p50 25.15 ms | -24.8% p50, 0 blank/flicker frames | `ext-image-copy-capture-v1`, 115 frames (`a23dc51be6` vs `197cfa4b2b`) |
| Large-tree search walk (400k files) | 65.76 ms wall / 50 ms user CPU | 56.13 ms wall / 35 ms user CPU | -14.6% wall / -30% user CPU (-40% on 300k) | Separate Linux builder, backend walk, 4 threads, 16 AB/BA pairs (`2f4d6e63f` vs first `#639` candidate `7e7b02ef79`, landed as `57c3650d5f`) |

- Upgraded `flea-gui` to `gpui-omarchy v0.3.0` (#610, #662, #673), caching static shell chrome, list row paint, captions, and measured text layouts (#621, #636, #661, #666), pacing scroll and motion on the frame clock (#668), and binding cached view state to its frame ID while refreshing shared shell slots on tab, rail, and chrome changes to prevent stale view-cache reuse panics (#685).
- Bounded grid picture memory, paced grid thumbnails with packed BGRA tmpfs handoff, added a persistent sandboxed `forkjail` image worker, decoded slot-sized list thumbnails, started preview picture workers on demand, and vectorized Quick Look reduction (#615, #618, #623, #625, #661, #663, #667).
- Eliminated idle periodic polling across watchers, in-process inotify Trash monitoring, direct Hyprland socket IPC, plugin idle checks, and the TUI (#563, #626, #628, #634, #659, #674, #676).
- Sped up large-folder scanning, `statx`, sorting, arena trimming, startup overlap, streaming protocol JSON decoding, Markdown layer painting, and allocator trimming (#559, #565, #566, #568, #619, #632).
- Overhauled search end to end: parallelized ripgrep contents search with up to 4 worker threads (2.06x to 2.21x faster median wall time with identical ranked hits), added packed 64-name columnar character bitmaps cutting 1M exact and no-match p50 by 16% to 31% (#609), compacted search rows to 8 bytes and dropped settled lookup tables (#627), shrank hit buffers and reclaimed close-time heap (-25 MiB 1M peak RSS, -13.2 MiB after-close PSS), allowed search to return matches after indexing 100,001 entries (warm 1M tree, 4 CPUs: first nonempty backend reply median 36.4 ms, down from 164.7 ms), prepared walk hashes and masks off lock (#639), visited selective basename postings (#616), reused query candidates, sorted folder listings, and query workers (#597, #611, #612), batched directory watches (#571), improved typed query ranking (#573), skipped broad candidate gathering (#569), and scored walks incrementally while skipping pseudo and idle-autofs mounts (#510, #542, @Alpakinator).

### Views, previews, and interactions

- Added optional resizable preview panes to both List view (#658) and Grid view (`preview.grid`, sharing the saved divider width with a distinct `preview-grid` Settings icon, #684), filled missing glass backdrops across List preview, non-Ready Grid states, empty search, and Columns remainders, and paired them with a pixel-snapped right-pane preview toggle icon and separator (#680).
- Enabled text selection across document previews (#657), clamped address-bar double-click word selection to valid UTF-8 boundaries (#685), added line-height wheel scrolling in text, code, Compare, and Markdown previews without loading-icon flicker (#488, #525, #540, #556, @atomicol, @peracchi), and honored EXIF orientation before stripping metadata in image conversion (#543).
- Made copy, cut, carry, and copy-path hotkeys act strictly on filter-visible selected rows in filtered listings (#678, #681, @muellan).
- Unified context and popup menu pointer hover parity regardless of Highlight on hover (#652, #677), selected unmarked rows on press (#506, #558, @MDrueke), honored per-folder `.hidden` files (#491, #549, @ahmedsrea), shaded hidden filenames (#500, #564, @filip-spaldon), and aligned the Trash Name header above row icons (#586, @filip-spaldon).
- In Columns, Active and Child folders follow the configured open mode (in double-click mode, one click selects and peeks, and two enter; Parent folders become Active on release), track widths and the divider stay fixed, and empty/no-match notices stay inside Active without layout jumps (#651). Kept Size-sorted order and selection atomic (#660), Quick Look stepping atomic with compact cards (#653), pane recovery and view transitions atomic (#654), and 100k scrolling smooth with isolated metadata probes (#655).
- Improved translucent glass contrast, lifted listing icons and folder chevrons, followed the Omarchy 4.6 Glassy opacity rule (#574, #602, #606, #650), painted marked rows with the theme selection fill (#669), aligned toolbar and status bar heights to 30 px (#629), restored scroll after keypress and improved picker contrast (#675), and exposed viewport controls to screen readers (#608, #614).
- Allowed browsing to continue beside a running Jobs card (#398, #496, #501, #554, @MISTERNEGATIVE21, @lbssousa, @kill74) and preserved list scroll position at scrolloff edges (#489, #550, @atomicol).

### Settings, search, plugins, and automation

- Fixed Settings search so typing immediately after `/` or clear lands cleanly without shell or Plugins focus interference, and added a scaled clickable search toggle icon to the Settings header (#682).
- Wired all Settings controls, live persistence updates, and plugin settings parity (#679).
- Let `keys.toml` take chords from built-in actions via `replaces` or unbind them via `action = "none"`, and added the Yazi preset (#426, #430, #539, @muellan, @Akuyumu).
- Allowed copying a search result's path while typing the query (#473, #528, @NicolasDorier).
- Made file picker parent path crumbs clickable (#354, #446, #485, @dyedfox, @manish0467, @lucaskup), fixed `Ctrl+L` from the save dialog filename field (#503, #527, @NicolasDorier), and confirmed multi-file selections on picker double-click (#570, #577, @MDrueke).
- Let plugins draw custom send-target marks in file menus (#441, #582, @JaxonWright), scope menu actions to folders (#383, @neuromante), and receive settings updates while idle (#493, #581, @JaxonWright).
- Multiplexed persistent JSON-RPC 2.0 sessions on the window IPC socket with a read-only snapshot and wait surface (#576, #637), and added read-only MCP CLI tools (`flea --mcp`) (#644).

### Drives, mounts, GPU, sharing, and desktop

- Excluded Vulkan drivers for suspended non-display GPUs so launching a window or file picker no longer wakes an idle discrete GPU on hybrid laptops (#664, #671, @wmertens).
- Refused compressed BigTIFFs over the decode budget before `glycin-image-rs` aborts (#656, #672, @atsyplenkov).
- Fixed a Grid panic wrapping RTL hover tooltips (#640, #642, @realazizk) and clamped Grid hover tooltips inside the viewport (#665, #670, @Synergy1610).
- Fixed opening non-`image/*` files with a generic image icon (#495, @adameq), replaced Folio cleanly on Omarchy 4.6 via `flea --default` with in-place dock pin swap, themeable icon templates, and `o.rebind` (#429, #601, #624, #631, @rez1-dev).
- Updated LocalSend to discover and send without a terminal and use the LocalSend 1.19 `send` subcommand (#504, #516, #521, #595, @ujo4eva, @aduv0000, @dreevelle), and updated AirDrop to bind sends to the peer MAC, listen on port 8770, and restore Wi-Fi after receiving (#459, #551, #562, @Pixel-Minions).
- Retried refused NTFS mounts read-only, refused FileVault volumes cleanly, and fixed unlock password eye/Backspace handling (#483, #494, #552, #560, @JonathanPitre).
- Uploaded regular files to MTP via `gio copy` (#537, #548, @jvlianodorneles), skipped automounting in row stats (#486, #545, @hachre), preferred filesystem root mounts over bind mounts (#515, #526, #536, @mecamangeg, @JonathanPitre), showed Network in the rail when no shares exist (#529, #555, @zorzysty), and refreshed git status on repository changes (#487, #499, #547, @muellan, @kill74).

Thanks to @adameq, @aduv0000, @ahmedsrea, @Akuyumu, @Alpakinator, @atomicol, @atsyplenkov, @dreevelle, @dyedfox, @filip-spaldon, @hachre, @JaxonWright, @JonathanPitre, @jvlianodorneles, @kill74, @lbssousa, @lucaskup, @manish0467, @MDrueke, @mecamangeg, @MISTERNEGATIVE21, @muellan, @neuromante, @NicolasDorier, @peracchi, @Pixel-Minions, @realazizk, @rez1-dev, @sette7blo, @Synergy1610, @ujo4eva, @wmertens, and @zorzysty.

## [0.4.3] - 2026-11-14

- A touchscreen works again on Wayland: a tap clicks, a double tap opens, and a moving finger scrolls List, Grid and the preview (#479, @nicolasfalesy).
- A window left open and idle no longer climbs in CPU and memory (#478, @Imacx-maria).
- A window whose graphics device was lost, by a driver reset or a GPU fault, draws again on its own instead of staying blank until it is closed (#478, @Imacx-maria).
- The first file or folder drag of a session shows its drag image at once instead of freezing the window (#463, @nicolasfalesy).
- A folder under a drag no longer says "copy here" for a moment before "move here".
- Thumbnails no longer go missing in Grid under a filter or a search, and a switch from a filtered Grid to List or Columns lands with the cursor row fully in view (#477, @muellan).
- After a delete the cursor stays on the place of the first deleted file in List, Grid and Columns, instead of following a row far away in a long folder (#476, @muellan).
- After a drop, a paste or a move the listing keeps its scroll position and cursor instead of jumping to the top.
- Folder sizes stay on screen while a folder is read again after a move, a paste or a change inside it, instead of blinking to the pending dot.
- In Settings > Keys the Keyboard Shortcuts hint no longer draws over the key rows at a fractional display scale (#482, @atomicol).
- A BitLocker partition shows as a locked drive and opens the unlock card, as a LUKS one does (#480, #481, @JonathanPitre).
- HDR video previews (HLG and PQ) keep their highlights instead of drawing overexposed (#474, @sixers).
- A 3MF project with many parts previews instead of ending the preview worker (#467, @ids444).
- Delete Permanently works on rclone mounts that renumber a file when it is renamed, for files and folders, and a refused delete no longer renames every object on the mount (#464, @lzm3, @jekitf).
- Folder sizes no longer cross into, or mount, autofs and network mounts below the folder being measured (#458, @hachre).
- A favorite whose folder comes back opens again without restarting Flea (#462, @nicolasfalesy).
- A phone folder that stops answering shows Reload in its not-responding state (#144, @mfilm77).
- A file dropped on a symlink that points at a folder lands in that folder, as on a folder row.
- Settings > View offers Wrap at row ends, off by default: in Grid, Right on a row's last tile moves to the next row's first and Left on a row's first tile to the previous row's last (#434, #433, @letargopausado-byte; #447, @manish0467; #439, @reverb256).
- Shift+Left and Shift+Right extend the selection in Grid. Both are new default keys in the listing, so a custom binding of either key no longer acts in List and Columns; the terminal interface and the sidebar are unchanged.
- With a filter on, Home, End, Page Up, Page Down, Left and Right follow the files being shown, whether Wrap at row ends is on or off.
- Under a filter that shows close matches, Shift with the arrows, Select All, and reveal after a click or a rename follow the order on screen.
- A filename too long for its row or tile shows whole in a tip while the pointer rests on it, in List, Columns and Grid (#352, @dyedfox; #214, @AksharP5).
- Ctrl+Left and Ctrl+Right move by word, Ctrl+Home and Ctrl+End reach the ends, and Shift extends the selection, in the address bar, Search, Filter, the rename field and the file chooser's name field (#466, @jotapesse).
- The file chooser goes Back and Forward with the mouse side buttons (#455, @chrizbee).
- The file chooser shows an application's own button label without its mnemonic underscore (#457, @derekroper).
- Folder size answers that repeat the size already shown no longer redraw their rows, and a small scroll keeps the size walks of rows still on screen (#400, @iccodes, @Loafer19).
- Leaving a folder stops a video thumbnail that is still decoding (#403, @k-kostin).
- Restore All in Trash finishes sooner on large selections, with the same recovery guarantees.
- A rename refused on the last visible row scrolls its message into view, in List, Columns and Grid.
- A click that ends a rename selects the row under the pointer even when the rename lands first.
- A click in Grid no longer pulls the cursor back to where List was scrolled.
- Print, Convert and Combine handle a path that holds a percent sign on ImageMagick 7.1.1.
- About > Updates names the package manager on every packaged install, and a keyboard rename that is refused says so in the rename sentence.
- The source builds on Rust 1.99 and later and is clean under Clippy on Rust 1.100.0. A source build through rustup selects Rust 1.100.0 from `rust-toolchain.toml`; a distribution cargo keeps its own compiler.
- The GUI library tests pass under default test parallelism, and the tools run on Python 3.15 (#456, #413, @reeseroyster).

Thanks to @AksharP5, @atomicol, @chrizbee, @derekroper, @dyedfox, @hachre, @iccodes, @ids444, @Imacx-maria, @jekitf, @JonathanPitre, @jotapesse, @k-kostin, @letargopausado-byte, @Loafer19, @lzm3, @manish0467, @mfilm77, @muellan, @nicolasfalesy, @reeseroyster, @reverb256 and @sixers.

## [0.4.2] - 2026-11-11

- A new search starts in the current folder (#451, @muellan).
- Large folders open at Tight row density instead of failing to load (#454, @austrasien).
- A second file paste queues behind a running transfer, with each job keeping its own progress, Cancel, receipt and Undo (#443, #444, @AksharP5).
- Copy, move, rename, Trash and delete act on the selected file when its name is not valid UTF-8, even beside a file with the same displayed name.
- A cross-drive move keeps its source intact if the new copy cannot be verified or a read-only parent prevents removal.
- Copies to removable drives confirm the written data before reporting completion, including encrypted USB drives, SD cards and Thunderbolt storage.
- Trash works on btrfs subvolume and bind mounts that GIO refuses, with listing, restore and Empty Trash supported (#436, @AkitaOnRails).
- Empty Trash from the sidebar keeps the current folder behind the confirmation card (#419, @k-kostin).
- Extract is available for several selected archives, with a separate job for each (#397, @MISTERNEGATIVE21).
- Extract, Compress, Convert and Combine publish complete outputs on rclone and WebDAV mounts without reporting a successful copy as failed (#370, @vitonique).
- Files with no known extension preview as text or code when their contents identify them, including executable scripts with a shebang (#377, @mtp13; #393, @filip-spaldon).
- A click on a playing video pauses it, and another click resumes it, in Quick Look and the preview pane (#424, @timothy-ecc).
- Videos with rotation metadata play in the right orientation without crashing the media helper on libmpv 0.41 (#450, @kevinpardo).
- A copy button beside the address bar copies the folder path, and a single click on empty address space opens the path editor (#327, @dpan).
- F3 toggles Dual and returns to the previous view, and Dual is remembered across relaunch.
- A folder open in both Dual panes keeps the same remembered sort in both (#179, @zm14).
- Settings > View offers Show tabs as icons, off by default (#308, @jlahijani).
- Settings > View can hide Omi in empty folders or stop the empty-folder messages rotating.
- Highlight on hover also controls sidebar, breadcrumb and share-row highlights, and stays off by default (#230, @alextakitani).
- Tag colors stay distinct from one another in listings and menus on the bundled themes.
- Columns thumbnails appear on every visible row at the chosen Row density.
- Dragging a selection band over a filtered listing marks only the files being shown.
- Up and Down in a filtered Grid move by the rows being drawn.
- Search keeps marked files, the cursor and the scroll position when files in its scope change.
- Search results still load when row density, text size or window height changes while the search is running.
- Filter and Sort stay disabled while Search is open, including while its query is being typed.
- One Enter in Search, Find or Filter opens the highlighted file or enters the highlighted folder.
- Fuzzy search highlights only the letters that matched, and long no-match headlines fit inside the pane.
- A double-click also selects a word in the card, Settings and Save-name fields.
- The address, rename, search, filter, Settings and Save-name fields offer a right-click menu with Undo, Cut, Copy, Paste and Select All.
- Dragging in the Save chooser name field selects text.
- Inline rename keeps the typed name and refuses the change if another file has replaced the selected one, whether rename started from the keyboard or the menu.
- Escape keeps an inline rename open while its change is pending, and renaming to a hidden name says why the row disappears.
- Carried files land in List, Columns, Grid and another Flea window; Escape in either window cancels the carry.
- The footer's Undo hint works on click, and completed undo and redo refresh the folder even when no file-watch event arrives.
- Undo and redo work inside the Trash view and show their receipts there.
- Restore recreates a missing original folder, and damaged Trash records no longer hide healthy entries.
- Empty Trash also removes leftover files and records omitted from the listing, and reports entries it cannot remove.
- Large Trash selections undo and restore faster.
- Tab and Shift+Tab reach Empty Trash, and the Trash view updates from the first real change after it opens.
- A single Permissions change and a Convert output can be undone, and Convert uses a free copy name when its output name is taken.
- Compress and Extract choose a free copy name when the destination name is taken.
- Archives keep names beginning with @ or a dash literally; ZIP skips pipes and devices and explains names it cannot preserve.
- Paste and Extract catch names that collide on a case-insensitive drive, and undo and redo preserve the original spelling, including on exFAT.
- Copy, folder-size walks and delete handle deeply nested folders without a stack overflow or running out of open files.
- Sparse files keep their holes when copied where the filesystem supports it, and Duplicate and Keep both work with names near the filename-length limit.
- A copy reports failure if its source is truncated before it finishes.
- Copies that exceed a shell file-size limit report an error without interrupting the rest of Flea.
- Convert and Combine keep percent signs in output paths literal.
- Eject and unmount refuse while a transfer uses the drive, name the running job, and keep the folder and transfer card in place.
- An open folder that disappears returns to its nearest surviving parent.
- Revisiting a folder recomputes its size when files have hard links outside it or the filesystem cannot report remote changes.
- Text and Markdown previews read UTF-16 and Windows-1252 text and omit the byte-order mark.
- CSV columns widen for longer values found while scrolling, and a spreadsheet's reading mark clears when the new sheet appears.
- Font previews use characters the font contains.
- Quick Look moves one file at a time over Grid, and opening it stops media in the Columns preview beneath it.
- End and Ctrl+End reach the final page of a code preview.
- Properties shows photo Camera, Lens, Exposure and Taken details.
- Empty files open in the application for their filename type.
- Permissions explains a read-only mode, keeps invalid Octal text for correction, retains the form after a failed change, and scrolls in a small window.
- Space toggles Always in Open With, and a failed launch keeps its reason visible.
- AirDrop shares one Receiving state across windows, stays responsive during changes, and shuts down cleanly on quit.
- AirDrop reports received files, links and failures in the footer and names the receiving device on send jobs.
- Shelf offers Copy to Clipboard for files (#361, @Ewerton).
- Plugin sidebar places keep their section titles and can draw the plugin's own mark (#418, @rms1982).
- Installed plugin executables start without an intermittent Text file busy refusal.
- Plugin menu actions reach the selected provider, and a refused destination keeps its reason.
- Settings opens at a wider size, long labels and hints fit, and keyboard-shortcut columns keep their chords whole.
- Job headings, plain-text file kinds and file-operation refusals read in the selected language, and right-to-left hints keep Latin key chords in order.
- Filenames in rows and breadcrumbs omit bidirectional override characters from their displayed text.
- A held settings lock opens a read-only session instead of hanging startup, and invalid saved settings start on defaults while preserving the original file.
- Settings and Favorites keep read and navigation errors visible instead of silently discarding them.
- Scrolling Favorites retries a stalled status check.
- Footer errors clear on their own, a new notice replaces an old error, and Retry appears only when another attempt can help.
- Failed-job reasons wrap inside the card, and network folders use their saved sidebar label without showing unknown free space as zero.
- Returning focus to Trash keeps keys on Trash, hidden controls leave the Tab order, and Tab and Shift+Tab move a menu's highlight.
- Tab-number and tab-move keys work from the sidebar, and a right-clicked Columns row keeps a visible menu target.
- Menus can open beside a running Jobs card, and Trash is refused before deletion is armed on a phone or mount without Trash.
- Ctrl+P reaches Print and appears in the menu's key hint.
- About identifies a flea-bin installation as a Release build.
- The TUI honors NO_COLOR, keeps menu and card focus visible, and draws readable image and 3D previews in monochrome and 16-color terminals.
- The TUI opens symlinked folders under the link's path and explains a broken link.
- TUI Find and Filter open the highlighted result with one Enter, and Right or l chooses a file in chooser mode.
- Ctrl+click in the TUI keeps the previously clicked row in the selection, and F5 reloads.
- The TUI preview, key sheet and Properties answer paging and first/last keys, and p plays or pauses TUI media.
- TUI Go to folder cleans up dots and trailing slashes without resolving links, and r copies a relative path.
- TUI editing and bulk rename use VISUAL before EDITOR and name a missing editor or helper program.
- TUI receipts remain visible during Find, modified Return and Space do not accidentally accept fields or toggle options, and the key sheet fits a short terminal.
- flea --help, -h and -V answer directly, and unknown options are refused.
- Arch packages declare their conflict with mutt so pacman explains the shared /usr/bin/flea path (#437, @synacktic).
- The command interface distinguishes a closed window from a window that dropped a request without replying.

Thanks to @AkitaOnRails, @AksharP5, @alextakitani, @austrasien, @dpan, @Ewerton, @filip-spaldon, @jlahijani, @k-kostin, @kevinpardo, @MISTERNEGATIVE21, @mtp13, @muellan, @rms1982, @synacktic, @timothy-ecc, @vitonique and @zm14.

## [0.4.1] - 2026-11-08

- The AirDrop plugin, off by default, sends files to nearby Apple devices and accepts incoming files from a notification; it is built on [owly](https://github.com/t4t5/owly/releases/tag/v0.4.0) by @t4t5 and needs a supported Wi-Fi card and the owly package (#369, @netmojo).
- The file menu shows Properties and Permissions, Show Hidden Files and Hide Code Icons move to the background menu, a customized menu list is kept, and Settings > Menus brings either row back.
- Relative Path in the Copy As flyout copies paths relative to the listed folder (#296, @root1945).
- Network's + lists nearby hosts when Settings > Places > List nearby hosts when adding a share is on, off by default (#343, @gdeyoung; #32, @nixfred).
- Dragging while renaming selects filename text, and a double-click selects a word in every text field (#396, @k-kostin).
- The > and < keys open or close every marked folder in place, and a folder toggles from its mark without moving the cursor or a flicker (#412, @muellan).
- The Save chooser names a new folder before it is made (#417, @MrVoicer; #304, @OldJobobo).
- Save is enabled for the caller's file name when the Save chooser starts in an empty folder (#428, @vitonique).
- The first window opens faster (#381, @chrispository).
- 4K HDR video previews play at full frame rate.
- An idle NVIDIA GPU on a hybrid laptop stays suspended while it drives no display, unless FLEA_VK_KEEP_NVIDIA=1 is set (#376, @neuromante).
- Trash rows stay drawn while scrolling, on a refresh and when Trash changes (#422, #423, @Loafer19).
- Columns rows draw at the chosen Row density (#388, @brianblakely).
- TUI folder sizes survive tab switches, and a folder is walked again only after it changes (#390, @brianblakely).
- Tab and clicks stay off an empty TUI preview, so q still quits (#389, @brianblakely).
- Git marks show on rows inside folders opened in place (#411, @muellan).
- Highlight today's dates takes effect and refreshes at midnight (#427, @muellan; #408, @filip-spaldon).
- The Flash image row is reachable from the keyboard when Flash opens from a drive, and the image chooser says why it failed (#416, #415, @simonhull).
- Updating under a Lua-configured Hyprland session closes 0.3.12 windows (#414, @simonhull).
- One Enter in the Find and Filter lines acts on the highlighted row.
- A copied file or folder takes its final name only once it is whole, so quitting mid-copy leaves no partial file.
- LocalSend finds peers, sends and cancels reliably, including large sends and many files.
- Office document previews finish, large spreadsheets included, by converting the first 30 pages for the preview.
- The extraction card keeps the item count and bytes in step and shows a time left only when it can be estimated.
- A Cancel click closes the Compress and Extract password cards and the Settings > Plugins Add and Remove cards.
- The Compress format chips, the Encrypt checkbox and the Compress and Extract fields answer clicks.
- Quick Look decodes large PNGs faster and keeps the shown item until the next one is ready instead of fading.
- A file drag survives a workspace switch in List, Columns and Grid.
- Switching back to a tab keeps its remembered sort direction.
- Inactive windows draw a gray list cursor.
- Each tag keeps its own hue on every theme, so red, orange and yellow tags no longer draw green on Hackerman.
- A live language switch translates sidebar place names, the Projects row included.
- When no graphics driver can open a window, Flea names vulkan-swrast in the user's language and lists each refused adapter on stderr.
- The copy card's spinner is back, held still and dimmed while a job waits.
- The sign-in fields open when an SMB share lists nothing without credentials.
- The Grid cursor lands in the same place every time a filter clears.
- A small Copy As menu shows the half-row cue, and the HTML Source header has its word spacing back.
- The key sheet and the TUI use one Russian word for Select.
- The field benchmark reads NVIDIA GPU memory from the driver (#380, @nchudleigh).

Thanks to @brianblakely, @chrispository, @filip-spaldon, @gdeyoung, @k-kostin, @Loafer19, @MrVoicer, @muellan, @nchudleigh, @netmojo, @neuromante, @nixfred, @OldJobobo, @root1945, @simonhull, @t4t5 and @vitonique.

## [0.4.0] - 2026-11-03

- Flea's window is drawn by a new GPU renderer built on GPUI, with every view, card, menu, preview and dialog of 0.3.12 carried over. Machines without a working Vulkan driver fall back to software Vulkan and then OpenGL, and when no renderer can open a window Flea says so and points to flea --tui.
- Flea follows the system language and includes the 50 languages Omarchy offers, with missing strings falling back to English (#43, @eachann1024).
- On non-Latin keyboard layouts, digits and letter keys reach their bindings by their position on a US keyboard, while Latin layouts keep the printed key and typed text is unchanged.
- Theme, font and Window Transparency changes reach an open window at once, and window and card corners follow Hyprland's rounding.
- Ctrl+G searches the contents of files in the open folder (#252, @passport0819).
- Name search tolerates typos without listing a near match beside a real hit.
- Folders expand in place in List view (#113, @muellan).
- A tab can be dragged into its own window or onto another window, and files drag between panes and windows.
- A tab change closes the filter, search and Quick Look, and the tab strip exposes its controls to accessibility tools.
- With Start in set to Last folder, Flea restores tab folders and their order (#353, @dyedfox).
- X carries selected files to another application without moving the pointer (#57, @jesedv).
- Open agent here starts Omarchy's agent in the folder being shown (#61, @jesedv).
- Dragging the window's top bar moves the window, and a user@host:/path location opens as a network share (#32, @nixfred).
- Text in Markdown, Source and code previews can be selected and copied (#332, @axelfontaine; #358, @avillagran).
- Clicks used to select text in a JSON preview no longer pass through to the listing (#331, @axelfontaine).
- Image previews replace the cached thumbnail with an original decoded for the preview frame (#371, @letsfkccp).
- Quick Look images use the display scale when they are decoded (#336, @gjouret).
- PDF previews reopen without the image-reader crash reported on 0.3.12 (#347, @FortyTwoFifty).
- Moving to another video in Quick Look starts a fresh player that plays at once (#364, @jessekalil; #365, @aholbreich).
- 3D models and toolpaths, including STL, OBJ, PLY, 3MF, STEP and G-code, preview in the preview column and Quick Look.
- Markdown tables size their columns to their contents.
- Properties on several items shows their combined size, kinds and counts (#316, @muellan).
- The filter matches every name in a large folder, and clearing a deep filter restores the listing (#315, @muellan; #318, @itsmunzir; #362, @hegjon).
- List rows update their hover after a re-read, and each pane keeps its own row details.
- Folder sizes and size sorting no longer walk into a network or rclone mount (#368, @group6digital).
- Properties waits for a folder's full size and says unknown when none could be read (#172, @nerdislb).
- Emptying a large Trash starts as a cancelable job while the window stays responsive (#321, @muellan).
- Delete on a location without Trash offers permanent deletion (#325, @tko76).
- Copy and move jobs queue while another transfer is running (#363, @jakovius).
- Send with rclone uploads a file or folder as a checked job with progress and cancellation (#176, @nerdislb).
- The extract card shows progress while 7z unpacks (#264, @MISTERNEGATIVE21).
- Extracting onto an rclone mount falls back to a checked copy when no-replace rename is unsupported (#370, @vitonique).
- Navigation stays responsive after a rename (#265, @mubshrx).
- Enter and Open open every selected file with its default application (#288, @murilocb; #350, @OldJobobo).
- Opening a program on a noexec volume or without its run bit says why it could not run (#330, @jesusalcaladev).
- Open in terminal uses the selected row's folder and opens Ghostty in a fresh instance (#373, @chrispository).
- F and B page text, Markdown, PDF and office documents in Quick Look and the preview column (#320, @muellan).
- Bulk rename buttons take a click and Edit in Terminal is reachable from the keyboard (#305, @muellan).
- Unlock and bulk rename cards grow with the text size (#310, @OldJobobo).
- Copy and cut marks line up in List, Columns and Grid (#242, @muellan).
- The Kind header and cells stay on the right while their divider is dragged (#348 and #349, @felixzsh).
- A narrow List pane drops optional columns in order, and hidden columns reserve no width (#333, @razmikb; #366, @aholbreich).
- F4 fits enabled columns even when the window is too narrow to draw them (#375, @aholbreich).
- A resting pointer does not leave a hover highlight while the keyboard drives the listing (#322, @AyushKr2003).
- A FUSE folder is read again when the window returns to it (#324, @gjouret).
- CSV and TSV previews keep quoted headers aligned after a UTF-8 byte-order mark (#355 and #356, @AksharP5).
- A match late in a long name no longer paints over the next column (#326, @joebaus).
- The text size keys work with Ctrl alone as well as Ctrl+Shift (#302, @root1945).
- An .otf font that the system types as an office file previews as a font (#314, @avillagran).
- The file picker rail lists the same places as the main rail (#205, @akitaonrails).
- The file picker filters names in Browse and Recent (#297, @NjengaFelix; #312, @pvpmartins; #319, @itsmunzir).
- A Save dialog can create and enter a folder without leaving the dialog (#304, @OldJobobo).
- Clicking an existing file in a Save dialog fills Filename and selects its stem (#337, @vitonique; #367, @aholbreich).
- The file picker accepts path presses and Ctrl+wheel Grid zoom and keeps the requested hidden-file setting (#338, @OldJobobo).
- The file picker follows the Single Click setting (#372, @jotapesse).
- A long menu label ends in an ellipsis inside its row (#214, @AksharP5).
- An internal NTFS volume stays listed with Show unmounted drives off, and an idle HFS+ drive unmounts cleanly (#232, @MiguelDebruyne).
- The network rail collapses automatic CIFS child mounts of the same share (#374, @EmilsValdmanis).
- Thumbnailer field codes expand inside options such as --output=%o (#339, @k-kostin).
- F3D thumbnailers receive expanded options and a bounded 3 GiB address-space allowance (#357, @not-that-nda).
- Previews release images when selection changes, and a crashed window is not relaunched in a loop (#151, @marvreichmann).
- Third-party plugins run as separate processes, with settings, menu actions, key bindings and previews drawn by Flea.
- Plugin startup failures identify the plugin that failed, and PLUGINS.md provides the protocol and working examples.
- Flea checks for and installs updates through the Omarchy Package Repository.
- Convert processes selected images as a batch (#269, @muellan).
- The terminal interface previews office documents and 3D models, searches names and contents, and gains Print and Convert cards.
- The terminal interface can clear its selection without clearing the filter (#164, @muellan; #317, @itsmunzir).
- Architecture documentation is split into indexed files so AGENTS.md fits within 32 KiB (#299, @wmfeht).
- The architecture notes describe the terminal interface that now ships (#198, @johnkattenhorn).
- The fetch_update warning is suppressed without requiring a newer Rust API (#334 and #335, @paulnunezm).
- Test and benchmark drivers report missing optional tools before starting (#344 and #345, @gdeyoung).

Thanks to @aholbreich, @akitaonrails, @AksharP5, @avillagran, @axelfontaine, @AyushKr2003, @chrispository, @dyedfox, @eachann1024, @EmilsValdmanis, @felixzsh, @FortyTwoFifty, @gdeyoung, @gjouret, @group6digital, @hegjon, @itsmunzir, @jakovius, @jesedv, @jessekalil, @jesusalcaladev, @joebaus, @johnkattenhorn, @jotapesse, @k-kostin, @letsfkccp, @marvreichmann, @MiguelDebruyne, @MISTERNEGATIVE21, @mubshrx, @muellan, @murilocb, @nerdislb, @nixfred, @NjengaFelix, @not-that-nda, @OldJobobo, @passport0819, @paulnunezm, @pvpmartins, @razmikb, @root1945, @tko76, @vitonique and @wmfeht.

## [0.3.12] - 2026-10-16

- Stock Transparent draws Flea the way Omarchy draws its own file browser, instead of stacking a second transparency on it (#323, @joebaus).
- A Window Transparency switch changes an open Flea window without a restart (#323, @joebaus).

Thanks to @joebaus.

## [0.3.11] - 2026-10-15

- Markdown and HTML render in Quick Look and the preview column (`r` toggles Source), with scripts and remote content blocked in HTML previews (#204, @fsrodrig).
- Tall previews fill the column above one facts line, and `i` switches to the full facts table (#208, @iccodes).
- CSV and TSV files preview as paged tables, camera RAW files preview from their embedded JPEG, and Quick Look adds font samples and side-by-side file compare (`y` copies unified patch); `F`/`B` page text and Markdown previews, and PDFs scroll as a continuous page stack in the preview column.
- Language icons are enabled by default in List, Grid, Columns, and Quick Look; code previews use theme colors, JSON previews pretty-print, GIFs animate while visible, and AppImages show their own icons.
- Media keys control preview playback, video playback keeps the screen awake, and the preview column edge is resizable.
- Dragging a file onto Trash in the sidebar trashes it with Undo (#235, @t1nk333r); files can also be dropped onto favorites and mounted drives in the sidebar with Undo.
- Mounted ISO images appear in the sidebar and detach their loop device on eject (#196, @MISTERNEGATIVE21; #234, @martythedev-tech).
- Save dialogs focus the filename field (#191, @dyedfox), the file picker inherits the saved hidden-file setting (#313, @choirib), and Downloads/Pictures/Videos default to newest first.
- Glassy mode gives file lists their own background opacity while keeping glass on the sidebar and window chrome.
- Thumbnail queue waits cleanly when all workers are busy (#268, @mrphonk), Grid tiles redraw after window shrink (#294, @dyedfox), PIE executables offer Run (#301, @Heus-Sueh), Cancel stops stalled FUSE copies (#144, @mfilm77; #247, @itsmunzir), and drive power-off checks mounted sibling volumes (#232, @MiguelDebruyne).

### Known issues

- Local-list startup uses 0.82-0.91 s of CPU, compared with 0.77-0.80 s in 0.3.10.
- Long sessions can retain render resources (#151, @marvreichmann).
- Office document previews can fail inside the sandbox; first previews from network shares, large-copy progress, and Dual scrolling need further latency work; and physical-phone and HFS+ fixes need hardware verification (#144, #247, #232).

Thanks to @iccodes, @fsrodrig, @dyedfox, @MISTERNEGATIVE21, @martythedev-tech, @t1nk333r, @mrphonk, @Heus-Sueh, @mfilm77, @itsmunzir, @MiguelDebruyne and @choirib.

## [0.3.10] - 2026-10-13

- Tags in Omarchy's colors, shared with Dolphin. T tags the selection, 1 to 7 pick a color, the menus gain a Tags row and flyout, a TAGS section can show in the sidebar (off by default), and search finds files by tag, such as the red tag.
- Pasting a folder onto one with the same name can merge the two, and undo puts both back as they were.
- Hovering a drag over a folder can open it (off by default), lists scroll while you drag near their edges, names that a stick's exFAT cannot hold are fixed before the copy, and an image on the clipboard pastes as a file.
- A run card shows what a script, program or AppImage will run and asks before starting it (#174, @dedeanth; #71, @nate8199).
- Bulk rename edits every selected name at once in your terminal editor, with swaps, bad lines and undo handled (#183, @muellan).
- Archives take a password for 7z, refuse to extract onto a drive without room, and open ISO images and package files.
- Encrypted drives unlock and relock in Flea, and flea --unlock does it from a terminal.
- A new image flasher writes an ISO or disk image to a USB stick and verifies every byte.
- An unlocked encrypted volume appears in the sidebar with its eject mark (#200, @akitaonrails).
- Back and forward return the cursor to the row it was on (#235, @t1nk333r).
- Listing a phone or network share no longer holds up the rest of Flea (#144, @mfilm77; #247, @itsmunzir).
- A WebDAV share's breadcrumb shows the name you saved it under (#237, @bthome; #246, @aholbreich).
- A refused WebDAV sign-in says the server did not accept the password, and a failure is no longer guessed as a TLS handshake failure from the address (#238, @bthome; #241, @GreyforgeLabs).
- Unmount is offered on every mounted volume, so a mounted NTFS drive can be unmounted from the sidebar (#232, @MiguelDebruyne).
- NFS and SMB shares that the system mounts appear under NETWORK in the sidebar, beside the shares Flea mounts (#257, @citizen-why).
- The file picker takes a typed path (#191, @dyedfox; #206, @akitaonrails; #256, @karacas).
- A drop on the Shelf's edge rail lands even after the rail has opened the card (#255, @liri2006).
- Flea skips Vulkan drivers for graphics cards the machine does not have (#248, @t1nk333r).
- Properties shows a folder's size and item count (#172, @nerdislb).
- A thumbnailer installed outside /usr, such as one under ~/.local, now runs inside Flea's thumbnail sandbox (#171, @matirossi93).
- Quick Look on an image that cannot decode and has no thumbnail yet waits for the row thumbnail and draws it, instead of showing "This image could not be read." (#263, @kevinbsr).
- Quick Look works when Flea was started with a relative path (#290, @fishandsheep).
- A copy or move onto a FAT or exFAT drive goes on past links, special files and names it cannot hold, and names what it skipped (#271, @jotapesse).
- Moving a folder onto an rclone mount that refuses no-replace renames no longer fails, and the move copies across with progress, cancel and the journal (#282, @protoavatar).
- Replacing a file on phone storage, where there is no Trash, works and Undo restores the old file (#261, @kosmicus).
- Copy, move or link follows the keys held at the drop, not at the start of the drag (#259, @muellan).
- The "/" filter narrows the rows in Columns view too (#260, @demostenex).
- A Shift range made after a scroll starts at the lone selected row, not at the cursor (#286, @dyedfox).
- Ctrl+V and Shift+Insert paste the first line of the clipboard into the filter and search lines (#287, @dyedfox).
- A bare digit switches to that tab (#284, @joebaus).
- With hidden files sorted last, a click on a file picker column header keeps them last, as every view does (#291, @KelpyShades).
- Grid view's selection band starts from the margin between tiles (#292, @KelpyShades).
- Flea can remember the view mode of each folder (#293, @carldx).
- The file picker remembers its sort (#281, @pedrosatin).
- The window can fade its background alone, leaving text and icons fully opaque (#274, @erikrjohansson).
- The system disk's other partitions, such as a Windows or second Linux install, show in the sidebar and follow Show unmounted drives, while boot and recovery partitions and the one holding / stay hidden (#215, @AyushKr2003; #217, @fsrodrig).
- Dual view's divider can be dragged and remembered, Tab reaches the rail, and Right on a rail row ejects it.
- Redo is also Ctrl+Shift+Z, the Tags flyout stays open while you pick, and a multi-selection's menu row reads "Rename N items…".
- Muted text meets 4.5 to 1 contrast, and a row that errored shows its state in words.
- A newer navigation cancels a listing that has stalled, so a slow folder no longer holds up the one you went to next.
- Search shows ranked results as you type: f opens it, Esc returns to the folder and the row you were on, and Enter keeps the results.
- Quick Look zooms an image with + and -, 0 returns to fit, and the media strip gains a volume track (#208, @iccodes).
- Properties shows a video's codecs and bit rate, and a photo's camera, lens, exposure and capture time (#208, @iccodes).
- A damaged volume that will not mount says why, with the system's reason as the detail (@maeandrew).
- In a pane without focus, selected rows keep a muted fill, and the sidebar lights the place that holds the current folder.
- Dialogs, panels and menus fade in and out the same way, and a long dialog keeps its title and buttons in view while its body scrolls.
- Window corners follow a Hyprland config reload without restarting Flea.

### Known issues

- Deselect all is not in 0.3.10. There is no menu row or key for it, and Escape clears the selection instead (#164).
- Dragging a file onto Trash in the sidebar is not in 0.3.10. The Trash row has no drop target, so it moves to a later release (#235).
- Mounted ISO images do not appear in the sidebar yet. Unlocked volumes do, and image rows move to a later release (#200).
- The thumbnail stall reported in #268 is not fixed in 0.3.10. PR #268 changes only the thumbnail test harness.
- HFS+ eject could not be reproduced, so it is not claimed for 0.3.10 (#232).
- The memory growth and crash in #151 have not been reproduced; the report stays open.
- On a folder whose first row is a video the field run drew Flea's window about 28 ms after 0.3.9's, 530 against 502 ms on 2,000 mixed files and 541 against 513 on 1,700 (medians of 3 runs, with 0.3.10 launched first every time). Rerun with each version launched first in half of 10 runs, the medians are 502.5 against 502.5 ms on 2,000 files and 507.5 against 503.5 on 1,700. On 100,000 text files the field run had them level, 505 against 510.
- PCManFM's window appears first on all three folders (448, 420 and 416 ms), and in the field run Thunar's also appeared before Flea's on the two media folders (513 and 507 ms against 530 and 541).
- On the two media folders Flea's window uses 93.5 and 93.6 MiB, fifth for window PSS after Thunar, PCManFM, Nemo and Strata (34.2 to 87.5 MiB). On 100,000 files it uses the least, 80.7 MiB.
- On the media folders Thunar, and on 1,700 files Nemo, settle sooner and use less CPU than Flea, but the bench measured no thumbnail work from either, so those columns are not ranked.

Thanks to @dedeanth, @nate8199, @muellan, @akitaonrails, @t1nk333r, @mfilm77, @itsmunzir, @bthome, @aholbreich, @GreyforgeLabs, @MiguelDebruyne, @citizen-why, @dyedfox, @karacas, @liri2006, @nerdislb, @matirossi93, @kevinbsr, @fishandsheep, @jotapesse, @protoavatar, @kosmicus, @demostenex, @joebaus, @KelpyShades, @carldx, @pedrosatin, @erikrjohansson, @AyushKr2003, @fsrodrig, @iccodes and @maeandrew.

## [0.3.9] - 2026-10-11

- Theme colors draw again on Qt 6.12, where QtQuick's own Color type hid the Omarchy palette and left every view black (#276, @jfg96; #278, @AndreasDellrud; #285, @zigmoo; #289, @playGitboy).

## [0.3.8] - 2026-10-05

- Copy, cut and paste reach the system clipboard, so they work between two Flea windows and with other file managers (#203, @akitaonrails).
- A drag between windows moves within a drive, copies across drives, and says the verb it will perform; a drop from another app follows that app's action (#212, @shawnyeager).
- Drop modifiers held at lift: Shift moves, Ctrl copies, Ctrl+Shift links.
- Trackpad scrolling matches Finder's speed, coasts after the fingers lift, and stretches at a list's ends; the mouse wheel is unchanged.
- [ and ] switch tabs, and tabs move by key or by drag (#163, @muellan).
- A middle click on a folder opens it in a new tab, and Ctrl+Return does the same for the folder under the cursor (#219, @matt-shearing; #229, @alextakitani).
- F5 and Ctrl+R reload the folder and say how many rows changed (#197, @johnkattenhorn; #80, @avillagran).
- A slow second click renames, a single click can open, and the list keeps context rows around the cursor.
- Escape can go up a folder, off by default (#29, @herr-brandt).
- Copy as copies the path, name or URI of the whole selection, and Ctrl+Shift+C copies its paths (#189, @AksharP5; #188, @AksharP5).
- Invert selection on V (#164, @muellan).
- Permissions takes several rows at once and shows mixed values (#220, @muellan).
- Paste as links and Show original in the menus.
- Make executable for a script with a shebang, and Open in terminal from the background menu.
- Recent in the sidebar, off by default, and favorites reorder by drag (#99, @morgoth).
- The keymap sheet finds menu rows, places and recent files, and ? opens it in Trash too (#227, @bcosta19; #228, @bcosta19).
- Kind sort breaks ties by extension (#190, @markallisongit).
- A Shift range keeps the rows already marked (#209, @muellan).
- Rename starts on the first try (#170, @MISTERNEGATIVE21).
- Return and keypad Enter confirm the file picker under the Mac preset (#225, @pomartel; #240, @GreyforgeLabs).
- The file picker gains a grid view with thumbnails and remembers the view last used (#191, @dyedfox).
- Markdown renders in Quick Look and the preview column, with Source one key away (#204, @fsrodrig).
- Markdown draws aligned tables (one too wide for its pane scrolls sideways and never splits a word), task lists, footnotes, nested lists and quotes, math and Mermaid diagrams, and the HTML a README uses: centered headers, pictures and badge rows, details, kbd, sub and sup.
- Previews appear about ten times sooner on a single move, and Quick Look shows the cached thumbnail while the full image decodes.
- The mouse forward button retraces a back, and does nothing while Trash is open (#236, @t1nk333r).
- Columns view's side columns follow files created, renamed or deleted by other programs (#244, @muellan).
- Every open tab can come back with Last folder.
- A revealed auto-hide sidebar takes its click, and a click-away rename commit keeps the clicked row.
- A key pressed right after clicking a selected name runs alone, with no rename editor opening behind it.
- Menus and flyouts widen to their widest row, so a long label is no longer cut beside its key hint (#213, @AksharP5).
- Menus, flyouts and the sidebar draw no scrollbar and keep no room for one; in a menu the wheel and trackpad move the highlight.
- A hung NFS, SMB or other network share no longer freezes Flea: listings, previews and file operations on it answer within seconds, and a slow rename or new folder says it is still running and finishes on its own.
- Moving 1,000 small files to a USB stick confirms every file on the stick before its source is removed, in about 4.3 s against 6.6 s for 0.3.7 measured the same way on the same stick (medians of 18 runs each; the 9.62 s in 0.3.7's notes came from a different harness).
- Undo and redo stay quick after a long session: one operation reads and writes the shared undo history once.
- Partitions with no filesystem, and EFI and other system partitions, no longer appear in the sidebar (#232, @MiguelDebruyne).
- A folder rename on an NFS server that refuses no-replace renames works in place (#245, @akitaonrails).
- Kernel NFS and CIFS mounts, and FUSE mounts outside home, appear with the network places.
- Tested on ext4, btrfs, xfs, f2fs, exfat, vfat, NTFS and NFS: renaming to a different case works on FAT, exFAT and NTFS, a copy over 4 GiB to FAT refuses before writing, mount and permission errors say why, and the status bar names every filesystem.
- One button style everywhere: every dialog, strip and card button draws the same frame, hover, press and focus ring.
- A focused field draws its own frame in the theme accent, and so does a focused protocol chip in the Network dialog.
- Rename uses the list view's editor in every view.
- The terminal version's rename editor no longer paints terminal control characters from a file name (#239, @GreyforgeLabs).
- flea-git now updates on every release with flea and flea-bin.
- The test suites run headless on an Omarchy box with no display, on Qt's generic theme (#253, @nixfred).

### Known issues

- A new window maps about 35 ms later than 0.3.7 on a local folder and about 50 ms later on a USB folder, so PCManFM's window appears first on both (532 and 550 ms against 464 and 524, medians of 5 runs); the startup cost is the first item for 0.3.9.
- USB folders rank fourth for GUI PSS among the file managers measured (third in 0.3.7; 88.9 MB against 86.4 MB for 0.3.7 in the same run) and NAS folders third; PCManFM skips thumbnails on removable and network media, and Flea's floor is the Quickshell and Qt base.
- On the NAS, Strata settles with slightly less CPU (1.38 s against 1.44 s), as in 0.3.7.
- Quick Look's first Space on a Markdown document whose first screen is a table draws about 37 ms later than other documents (60 ms against about 23 ms), still ahead of Strata's 104 ms.
- The 5 GB memory growth and crash in #151 have not been reproduced; the report stays open.
- The NFS problem reported on 0.3.5 remains unexplained.
- The memory and CPU items deferred from 0.3.7 (List view memory, USB anonymous memory, the NAS backend's executable PSS, the driven navigation CPU cost and a 2-3 ms cached image-folder revisit) were not measured again for this release and move to 0.3.9.

Thanks to @akitaonrails, @shawnyeager, @muellan, @matt-shearing, @alextakitani, @johnkattenhorn, @avillagran, @herr-brandt, @AksharP5, @morgoth, @bcosta19, @markallisongit, @MISTERNEGATIVE21, @pomartel, @GreyforgeLabs, @dyedfox, @fsrodrig, @t1nk333r, @MiguelDebruyne and @nixfred.

[Unreleased]: https://github.com/thisisgm/flea/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/thisisgm/flea/compare/v0.4.3...v0.5.0
[0.4.3]: https://github.com/thisisgm/flea/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/thisisgm/flea/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/thisisgm/flea/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/thisisgm/flea/compare/v0.3.12...v0.4.0
[0.3.12]: https://github.com/thisisgm/flea/compare/v0.3.11...v0.3.12
[0.3.11]: https://github.com/thisisgm/flea/compare/v0.3.10...v0.3.11
[0.3.10]: https://github.com/thisisgm/flea/compare/v0.3.9...v0.3.10
[0.3.9]: https://github.com/thisisgm/flea/compare/v0.3.8...v0.3.9
[0.3.8]: https://github.com/thisisgm/flea/releases/tag/v0.3.8
