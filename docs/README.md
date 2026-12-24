# Documentation

Flea's documentation is grouped by audience below.

## User guides

- [Installing Flea](install.md) - packages, build and runtime dependencies, desktop integration, and removal.
- [Appearance and desktop behavior](appearance.md) - transparency (`background-alpha`), `colors.toml` / desktop color fallbacks, and drag modifiers.
- [Custom icons and icon packs](icon-packs.md) - per-item overrides, desktop folder metadata, and icon packs.
- [Custom keybindings](../PLUGINS.md#custom-keys-and-menu-action-keys) - overriding or unbinding keys in `$XDG_CONFIG_HOME/flea/keys.toml`.
- [Omarchy bar shelf](../shelf/README.md) - bar widget setup, shelf shortcuts, and Hyprland binding.
- [GUI renderer fallback](gui-renderer.md) - Vulkan/OpenGL adapter selection, hybrid GPU handling, and diagnostics.

## Benchmarks

- [0.6.0 benchmarks (2026-12-24)](bench/0.6.0-20261224.md) - 8-app field medians (Strata 1.5.1, Folio 0.8.7), 1M-file search (`fff` 0.12.1, FSearch 0.3.3), observed ranges, and CSVs.
- [0.5.2 benchmarks (2026-12-18)](bench/0.5.2-20261218.md) - 8-app field medians (including Folio 0.8.7), 1M-file search, observed ranges, and CSVs.
- [0.4.0 candidate benchmarks (2026-11-02)](bench/0.4.0-20261102.md) - medians, observed ranges, CSVs, and methodology notes.
- [Benchmark methodology](benchmarks.md) - field benchmark fixtures, settling criteria, and measurement harness.
- [Thumbnail format capability](bench/capability.md) - which image and video formats each tested file manager can thumbnail (2026-09-01, pre-0.4.0, unranked).
- [Historical datasets](bench/) - 0.3.3, 0.3.10, and release-candidate CSVs with their manifests.

## Developer and contributor docs

- [Contributing](../CONTRIBUTING.md) - PR rules, bug report expectations, and core vs plugin scope.
- [Plugins](../PLUGINS.md) - writing, validating, installing, and debugging Flea plugins ([plugin-protocol.json](plugin-protocol.json) holds the schema).
- [Development checks](development-checks.md) - local hooks, Clippy ratchet, and commit/CI checks.
- [GPUI source gate](../tools/gpui-lint.md) and [Rust AST rules](../tools/ast-grep/README.md) - static lint rules for native GUI and Rust code.
- [Translation catalogs](../i18n/README.md) - catalog keys, plural rules, and MIME fallbacks.
- [Visual test scenes](../ci/visual/README.md) - native scene manifests, presentation receipts, and geometry capture.
- [Headless search benchmark](../tools/flea-searchbench/README.md) - search engine campaign runner and corpus setup.
- [Backend protocol](protocol.md) - newline-delimited JSON protocol for `flea --backend`.
- [Window IPC](ipc.md) - `flea ipc` quick start, wire format, targets, exit codes, and test harnesses.
- [Volume helper](volumes.md) - `flea-udisks` commands and error codes.
- [Releasing Flea](release.md) - release tagging, CI workflows, tarballs, and Omarchy Package Repository (OPR) sync.
- [Changelog](../CHANGELOG.md) - release history, per-release notes (`docs/release-notes-*.md`), and [GitHub Releases](https://github.com/thisisgm/flea/releases).
- [Security policy](../SECURITY.md) - supported versions and vulnerability reporting.
- [In-tree license notices](licenses/yazi-normalizer-MIT.txt) - MIT notice for the adapted search normalizer.

## Compatibility contracts

- [CLI contract](cli-contract.md) - CLI compatibility with `v0.3.12` and deliberate `0.4.0+` deltas.
- [State compatibility](state-compat.md) - XDG config, state, cache, and desktop integration file formats.
- [Legacy window upgrade](legacy-window-upgrade.md) - live handoff when replacing a running `0.3.12` window.

## Architecture and historical notes

- [Architecture index](architecture/README.md) - backend and design reference (pre-0.4.0 QML sections are listed as historical in the index note).
- [Quickshell API notes](quickshell-api.md) - archived pre-0.4.0 Quickshell reference retained until QML removal completes.
