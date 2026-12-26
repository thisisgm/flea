# The seven load-bearing rules

Full specification for the seven invariants summarized in [AGENTS.md](../../AGENTS.md#the-seven-load-bearing-rules).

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
   The remaining hasvk classification in `src/vulkan.rs` serves the absent-driver filter,
   rather than selecting an OpenGL launch for an older Intel GPU.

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
   control-group CPU column (see [Testing](../architecture/testing.md)).
