# Flea

A GUI file manager for Linux, keyboard first, native to Omarchy.
It covers local browsing, remotes, search, disk operations, encrypted drive unlock/lock
(`src/unlock.rs`), and Flea's own terminal interface (`flea --tui`, `src/tui`).

## Reading the architecture reference

Read the seven load-bearing rules below before changing the implementation. Then
read the sections relevant to the task through the section routes at the end of
this file or the [architecture index](docs/architecture/README.md). Source
comments that cite `AGENTS.md "<Section>"` resolve through that index, which
links directly to every original heading and subsection.

Use the module map to locate implementation owners, Testing for verification,
and File budget for file limits. Read the listing, preview, thumbnail, or write
sections when changing those paths. Source paths are relative to the repository
root; markdown links are relative to the document containing them.

## GPUI design review

The [GPUI Kit design guides](https://gpui-kit.com/docs/design-guides/) are Flea's
design standard. Read them before changing the UI and at the start of every
review round. On resuming work, reread this section and the last round's findings.
Identify the task a change improves, then verify it against the original UI.
Preserve what already works. A score or contrast measurement alone does not
justify adding another cue.

- Show each state once. Keep the full-row highlight in menus, submenus and
  Settings. Never add an inset box around a highlighted row, icon or slider.
  Use the existing track and thumb for volume focus and the text selection
  fill for rename. Avoid extra dots, badges, stripes and underlines. Retain
  functional boundaries, keyboard focus, IME composition and drag targets.
- Focused buttons use a borderless fill. Toolbar controls and secondary
  buttons use a tonal fill. Never add a focus ring or inner border.
- The active toolbar view mode (List, Columns, Grid or Dual) highlights only
  its icon ink at rest. A plate appears only on hover, press or keyboard focus.
- Resize dividers app-wide use only the mouse resize cursor and 1 px accent
  hairline on hover or drag, never a centered resize icon or mark on the
  divider.
- Fix legibility in the existing foreground, fill or weight. Keep focus,
  selection and hover distinguishable. Hover must leave keyboard actions on
  their current target, except in popup and context menus (decided 2026-12-13).
  These menus always move their single active highlight and open submenus when
  the pointer crosses into a different enabled row, regardless of Highlight
  on hover. Motion within a row leaves keyboard and wheel targets untouched.
  Give each built-in Settings option a distinct, meaningful icon. Check the
  rendered artwork as well as the icon name.
- Trace shared painters to every caller. Compare original and candidate
  native captures at the same scale. Exercise rest, hover, press, keyboard
  focus, selection, disabled state, editing and dismissal where applicable.
  Check that the original appearance and keyboard target return on exit.
- In a whole-app round, cover toolbars, paths, tabs, headers, the full Home
  sidebar, List, Columns, Grid, Dual, previews, Quick Look and media controls,
  picker, Settings sections and search, menus, editors, search and filters,
  dialogs, Trash, Network, drives, transfers, empty, loading and error states,
  and the status bar. Check narrow and wide layouts, text scaling, long and
  mirrored labels, light, dark and glass themes.
- Record evidence and gaps by surface. A new inner frame, duplicated cue or
  unverified required state blocks approval. Recheck the affected interaction
  and all shared callers after a fix.

## The seven load-bearing rules

Since 0.4.0, Flea's shipped GUI is native GPUI (`crates/flea-gui`, launched by `src/gui/`), and
`FLEA_FRONTEND=qml` is refused. Each rule below states the enduring engineering invariant and its
live owner; pre-0.4.0 QML figures are kept only where they record the original measurement that
established the invariant.

1. **Every per-file operation stays scoped to the viewport.** Icons, MIME sniffing, folder sizes,
   and thumbnails stay inside the visible rows. Most of the measured difference on a large
   directory comes from this: compared file managers stat every entry in a 100,000-file folder
   while Flea stats only the initial viewport window (350 entries). `crates/flea-gui` owns the
   viewport-sized held window and requests `window(start, count)` from `flea --backend` only when
   that window drifts.

2. **Views render from the row count and virtualized visible slice, never a materialized full list.**
   List, columns, and grid views in `crates/flea-gui` render only visible rows from the held
   viewport window rather than instantiating elements for every entry in a directory. Keeping row
   allocation bounded to the viewport avoids frame drops and linear memory growth when counts or
   windows change.

3. **`list` answers with the first screenful, unasked.** The window starts at row 0 unless
   `select` names a row at or past `first`, in which case `Listing::first_start` in
   `src/backend/listing.rs` centers the window around that row (clamped to the end of the listing).
   The GUI sends one `list` request and
   consumes the paired `listed` and initial `rows` replies before swapping the held window.
   Asking for rows in a separate round trip was measured at 64 ms versus 4 ms riding along with
   `list`.

4. **Prewarm stays disabled until it is both safe and faster.** The `flea --prewarm` producer
   exists, but earlier UI-reader experiments measured slower than the live path (485 ms vs 439 ms,
   and 469 ms vs 437 ms) and risked stale reads; `tools/flea-first-paint` preserves the
   comparison. Production startup opens directly through the live backend listing path and keeps
   prewarm disabled until freshness and a real speedup are proven.

5. **The GPUI launcher leaves adapter selection to GPUI.** `src/main.rs` sends a window
   launch to `gui::exec_gpui`, which finds `flea-gui` beside the launcher first and then on
   `PATH`, settles the shared view state and replaces the launcher with that executable;
   `ui/boot/shell.qml` is no longer a launch route.
   `src/gui/gpui_renderer.rs` removes `QSG_RHI_BACKEND`, `FLEA_RENDERER_AUTOMATIC` and
   `QT_VK_PHYSICAL_DEVICE_INDEX` from the child environment, drops an inherited
   `FLEA_VK_PIN` and its ICD list, and adds no display GPU pin or Vulkan probe cache.
   GPUI uses compositor feedback and checks adapters against the window surface.

   **The ICD filter remains.** Before the exec, `src/icdexclude.rs` can set
   `VK_LOADER_DRIVERS_DISABLE` for known driver manifests whose hardware is absent or idle, with
   `FLEA_VK_DISABLE` holding the filter Flea wrote. `src/icdidle.rs` adds NVIDIA's
   manifests while an NVIDIA GPU drives no display beside one that does and has its own
   driver, so the dGPU stays suspended. `src/icdsleep.rs` drops any GPU whose PCI device and DRM
   cards all read `power/runtime_status` "suspended" and own no connected connector, but only beside
   an awake GPU that an installed hardware driver drives, so a lone or all-suspended GPU keeps its
   driver. `FLEA_VK_KEEP_NVIDIA=1` or a PRIME offload variable keeps them under both rules.
   An operator's nonempty driver override or a loader settings file prevents that automatic
   exclusion; an inherited filter still matching Flea's marker is reconsidered.
   `src/open.rs` and `src/terminal.rs` remove Flea's marked filter and legacy display pin
   from programs they launch, preserving an operator's unmarked choices.
   On a Gen7 or Gen8 Intel (hasvk-only) box, `src/icdexclude.rs` also disables
   `libvulkan_intel_hasvk.so` while keeping Lavapipe available so GPUI prefers hardware OpenGL
   without losing software fallback; `FLEA_GPUI_BACKEND=vulkan` keeps hasvk enabled, and
   `FLEA_GPUI_BACKEND=opengl` (or `gl`) forces OpenGL. Gen5/Gen6 Intel GPUs stay outside the
   hasvk class and keep Lavapipe fallback untouched.

6. **Inactive views must not do live model, layout, or input work.** Only the active view mode
   renders, binds focus, and schedules viewport work in `crates/flea-gui`. Keeping hidden views
   alive in the pre-0.4.0 QML tree cost 110 -> 232 -> 262 bytes/row across one, two, and three
   views on the 100,000-file fixture and allowed hidden views to steal keyboard focus; do not
   reintroduce hidden live view trees or focus leaks in GPUI.

7. **Keep benchmark claims honest and complete, including media memory.** The current 0.4.0
   candidate measurements live in `docs/bench/0.4.0-20261102.md` (superseding the pre-0.4.0
   2026-09-03 QML media figures). Flea has the lowest medians in the 100,000-file and 1M-search
   tables, while the 2,000-entry media fixture still shows higher partial PSS than Thunar and Nemo
   and remains open for future optimization. Always measure sandboxed helper work via the
   control-group CPU column (see "Testing").

## Architecture section routes

Each link leads to a top-level architecture document. The
[architecture index](docs/architecture/README.md) includes subsections and frontend status notes.

- <a id="two-phase-listing"></a>[Two-phase listing](docs/architecture/two-phase-listing.md)
- <a id="the-open-directory-is-watched"></a>[The open directory is watched](docs/architecture/the-open-directory-is-watched.md)
- <a id="mount-workers"></a>[Mount workers](docs/architecture/mount-workers.md)
- <a id="the-listing-swap"></a>[The listing swap](docs/architecture/the-listing-swap.md)
- <a id="the-preview-swap"></a>[The preview swap](docs/architecture/the-preview-swap.md)
- <a id="why-the-listing-is-an-arena"></a>[Why the listing is an arena](docs/architecture/why-the-listing-is-an-arena.md)
- <a id="the-listing-arena-returns-to-the-os"></a>[The listing arena returns to the OS](docs/architecture/the-listing-arena-returns-to-the-os.md)
- <a id="a-name-that-is-not-utf-8-is-carried-exactly"></a>[A name that is not UTF-8 is carried exactly](docs/architecture/exact-names.md)
- <a id="prewarm"></a>[Prewarm](docs/architecture/prewarm.md)
- <a id="the-first-window"></a>[The first window](docs/architecture/the-first-window.md)
- <a id="predictable-path-writes"></a>[Predictable path writes](docs/architecture/predictable-path-writes.md)
- <a id="the-state-file"></a>[The state file](docs/architecture/the-state-file.md)
- <a id="modes"></a>[Modes](docs/architecture/modes.md)
- <a id="the-file-chooser-portal"></a>[The file chooser portal](docs/architecture/the-file-chooser-portal.md)
- <a id="show-in-folder"></a>[Show in folder](docs/architecture/show-in-folder.md)
- <a id="updates"></a>[Updates](docs/architecture/updates.md)
- <a id="make-flea-the-default-in-settings--about"></a>[Make Flea the default, in Settings > About](docs/architecture/make-flea-the-default-in-settings--about.md)
- <a id="module-map"></a>[Module map](docs/architecture/module-map.md)
- <a id="where-the-backend-binary-comes-from"></a>[Where the backend binary comes from](docs/architecture/where-the-backend-binary-comes-from.md)
- <a id="every-component-needs-a-qmldir-line"></a>[Every component needs a qmldir line](docs/architecture/every-component-needs-a-qmldir-line.md)
- <a id="where-the-ui-patterns-come-from"></a>[Where the UI patterns come from](docs/architecture/where-the-ui-patterns-come-from.md)
- <a id="how-the-list-renders"></a>[How the list renders](docs/architecture/how-the-list-renders.md)
- <a id="the-list-model"></a>[The list model](docs/architecture/the-list-model.md)
- <a id="file-budget"></a>[File budget](docs/architecture/file-budget.md)
- <a id="the-key-table-is-generated"></a>[The key table is generated](docs/architecture/the-key-table-is-generated.md)
- <a id="testing"></a>[Testing](docs/architecture/testing.md)
- <a id="fixtures"></a>[Fixtures](docs/architecture/fixtures.md)
- <a id="mime-aliases"></a>[MIME aliases](docs/architecture/mime-aliases.md)
- <a id="thumbnail-cache"></a>[Thumbnail cache](docs/architecture/thumbnail-cache.md)
- <a id="thumbnailer-specs"></a>[Thumbnailer specs](docs/architecture/thumbnailer-specs.md)
- <a id="thumbnail-sandbox"></a>[Thumbnail sandbox](docs/architecture/thumbnail-sandbox.md)
- <a id="thumbnail-worker"></a>[Thumbnail worker](docs/architecture/thumbnail-worker.md)
- <a id="preview-worker"></a>[Preview worker](docs/architecture/preview-worker.md)
- <a id="markdown-figures"></a>[Markdown figures](docs/architecture/markdown-figures.md)
- <a id="thumbnail-pool"></a>[Thumbnail pool](docs/architecture/thumbnail-pool.md)
- <a id="thumbnail-trace"></a>[Thumbnail trace](docs/architecture/thumbnail-trace.md)
- <a id="thumbnail-requests"></a>[Thumbnail requests](docs/architecture/thumbnail-requests.md)
- <a id="a-drag-survives-a-workspace-switch"></a>[A drag survives a workspace switch](docs/architecture/a-drag-survives-a-workspace-switch.md)
- <a id="drag-to-trash"></a>[Drag to Trash](docs/architecture/drag-to-trash.md)
- <a id="backend-memory-levers-that-were-measured-and-dropped"></a>[Backend memory levers that were measured and dropped](docs/architecture/backend-memory-levers-that-were-measured-and-dropped.md)
- <a id="write-operations-and-the-undo-journal"></a>[Write operations and the undo journal](docs/architecture/write-operations-and-the-undo-journal.md)
- <a id="deliberate-corners"></a>[Deliberate corners](docs/architecture/deliberate-corners.md)
- <a id="the-image-flasher"></a>[The image flasher](docs/architecture/the-image-flasher.md)
