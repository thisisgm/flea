# Flea 0.5.2

- Custom folder and file icons via GIO `metadata::custom-icon`, `.directory` entries, and zero-code icon packs (#530, @ArthurWillers).
- Quick Look previews for glTF 2.0 and GLB 3D models (#696, @electricganesha).
- Google Drive sidebar place plugin, plus SVG marks for the Syncthing and Torrent plugins.
- Inline favorite renaming from the sidebar context menu (#448, @vmarcinko).
- Right-to-left (RTL) and bidirectional filenames keep extensions and trailing year or version tokens in visual order across List, Columns, Grid, hover tips, tabs, Properties, and Trash (#719, @ahmedsrea).
- Standard cut, copy, and paste across dialogs and text inputs, including Connect to Server and archive password modals (masked password fields allow pasting while blocking copy and cut).
- Hardened Linux and non-FHS parity across Arch, Fedora, NixOS, Omarchy, openSUSE, and Ubuntu: standalone Language subpage in Settings > About, Hyprland-only options hidden on non-Hyprland sessions, distro-neutral copy, and `~/.gvfs` hidden from Network (#701, @dirkvdb).
- Single-image open passes only the selected image (#706, @dirkvdb), TIFF decode budgets and TUI EXIF orientation apply consistently, and Glassy Search/Trash chrome, IME composition, filter guards, and portal parity are unified.
- Lower media session RAM, packed backend startup layout, smaller Nix flake nixpkgs tarball fetches (@SimplyMao), automated `stable.json` and nightly update feeds, and Rust 1.100.1 / Edition 2024.

Thanks to @ahmedsrea, @ArthurWillers, @dirkvdb, @electricganesha, @SimplyMao, and @vmarcinko.
