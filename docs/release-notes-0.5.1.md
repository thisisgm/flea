# Flea 0.5.1

- Install and run Flea natively on NixOS via the repository flake (`packages`, `overlays.default`, and `homeManagerModules.default`), with shared MIME lookup across `XDG_DATA_DIRS`, bubblewrap preview and thumbnail support on non-FHS Nix store layouts, and a NixOS guard in `packaging/install.sh` (#689).
- Provide custom regular-file icons by MIME type (exact match, canonical alias, or `type/*` wildcard) through the new opt-in `file-icons` plugin API across List, Grid, and Columns, while keeping Flea's built-in icons unchanged by default and preserving folders, symlinks, and decoded thumbnails (#687, #692, @qwlp).
- Stop spurious `Quick Look could not draw ...: the decode failed` terminal logs when browsing or previewing `.mp4`, `.mkv`, camera RAW, and other non-image files by routing them directly to `flea --preview-raster` instead of the photo worker (#690, #697, @ahmedsrea).
- Keep `tests/figure-package.sh` on the host architecture when validating packages on `aarch64`.

Thanks to @ahmedsrea and @qwlp.
