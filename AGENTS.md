# Flea

Keyboard-first Linux GUI file manager native to Omarchy: local browsing, remotes,
search, disk operations, encrypted drive unlock/lock (`src/unlock.rs`), and terminal
UI (`flea --tui`, `src/tui`). Shipped GUI since 0.4.0 is native GPUI (`crates/flea-gui`,
launched by `src/gui/`); `FLEA_FRONTEND=qml` is refused.

## The seven load-bearing rules

1. **Viewport-scoped per-file work:** icons, MIME sniffing, folder sizes, and
   thumbnails stay inside visible rows (`crates/flea-gui` requests `window(start, count)`
   only on drift).
2. **Virtualized views only:** list, columns, and grid in `crates/flea-gui` render
   only visible rows from the held window, never a materialized full list.
3. **First screenful rides on `list`:** the GUI consumes paired `listed` + initial
   `rows` before swapping (`Listing::first_start` in `src/backend/listing.rs` centers
   `select` when at or past `first`).
4. **Keep `flea --prewarm` disabled:** production startup opens via the live backend
   listing path until freshness and a real speedup are proven.
5. **Leave GPUI adapter selection to GPUI, keep the ICD filter:** `gui::exec_gpui`
   strips legacy Qt/pin env vars with no GPU pin; `src/icdexclude.rs`, `src/icdidle.rs`,
   and `src/icdsleep.rs` exclude absent/idle dGPUs unless overridden.
6. **Inactive views stay inert:** only the active view mode renders, binds focus,
   and schedules viewport work in `crates/flea-gui`.
7. **Complete benchmark reporting:** current 0.4.0 figures (including open media
   memory) live in `docs/bench/0.4.0-20261102.md`; measure sandboxed helper work
   via the control-group CPU column.

## Read on demand

- **Changing UI or running a GPUI design review:** [`docs/agents/gpui-design-review.md`](docs/agents/gpui-design-review.md)
  and the [GPUI Kit design guides](https://gpui-kit.com/docs/design-guides/) before
  editing and at each review round.
- **Touching viewport windows, `list`/prewarm startup, GPUI launcher/Vulkan ICD
  filters, view lifecycle, or benchmarks:** [`docs/agents/load-bearing-rules.md`](docs/agents/load-bearing-rules.md)
  (full rationale, env vars, modules, and figures).
- **Locating module owners, file caps, or verification commands:**
  [Module map](docs/architecture/module-map.md),
  [File budget](docs/architecture/file-budget.md),
  [Testing](docs/architecture/testing.md).
- **Changing listing, preview, thumbnail, write/undo, mounts, portal, or resolving
  `AGENTS.md "<Section>"` comments:** [architecture index](docs/architecture/README.md).

Source paths are relative to the repo root; markdown links are relative to their
containing file.
