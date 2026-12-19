# Custom icons and icon packs

Right-click one item in List, Columns, or Grid and choose **Change Icon...**. Pick a preset or enter a freedesktop icon name or the absolute path to an SVG, PNG, or WebP. **Reset to Default** removes the Flea override and removes the folder's `Icon=` entry when **Also save to .directory** is checked. Applying an icon enables **Per-folder custom icons** automatically.

Flea stores exact absolute path overrides in `$XDG_CONFIG_HOME/flea/custom-icons.toml` (usually `~/.config/flea/custom-icons.toml`). They also work for symlinks, individual files, and absolute paths on read-only or mounted network locations.

```toml
[paths]
"/home/you/Projects" = "folder-code"
"/home/you/Documents/notes.md" = "/home/you/Pictures/note.svg"
```

On writable local folders, **Also save to .directory** shares the icon with other file managers. The checkbox starts unchecked. Flea reads the `Icon` key in the `[Desktop Entry]` section. It accepts theme names, absolute image paths, local `file://` URIs, and relative image paths inside the folder. It also reads GIO's `metadata::custom-icon` and `metadata::custom-icon-name` when the folder has no usable `.directory` icon. To remove a GIO override, use the file manager that set it or clear both attributes with `gio set -t unset <folder> metadata::custom-icon` and `gio set -t unset <folder> metadata::custom-icon-name`.

## Make a pack

Under **Settings > Display > Icons**, use **Open icons folder** to create and open the icons directory. On first use, Flea adds `example-pack/pack.toml` and a README. Put images and a `pack.toml` manifest in a subdirectory under `$XDG_CONFIG_HOME/flea/icons/`. Reopen Settings to discover new packs.

```toml
name = "My Pack"
author = "Your name"
theme = "Papirus-Dark" # Optional freedesktop icon theme fallback

[folders]
default = "folder.svg"
Projects = "folder-code.svg"
"agent-*" = "folder-robot.svg"
"*_check" = "folder-check.svg"

[names]
LICENSE = "license.svg"
README = "readme.svg"
".gitignore" = "git.svg"
"Cargo.lock" = "cargo.svg"

[extensions]
rs = "rust.svg"
md = "markdown.png"

[mime]
"application/pdf" = "pdf.svg"
"video/*" = "video.webp"
```

All asset paths are relative to the pack and must stay inside it.

- For files, optional `[names]` entries match the whole file name, including any leading dot and extension. Flea tries the exact spelling first, then a case-insensitive name, then `[extensions]`, then `[mime]`. MIME matches use exact names, aliases, then type wildcards.
- For folders, Flea tries an exact name, a case-insensitive name, then each `*` pattern in manifest order. The first matching pattern wins. Patterns match the whole folder name case-insensitively. Each `*` matches zero or more characters, and consecutive stars work like one star. The reserved `default` key supplies the final fallback.
- When literal keys differ only in case, the first declared key wins the case-insensitive lookup.
- Flea skips empty keys and keys containing a slash or control characters (including NUL) in `[names]` and `[folders]`. A pack can load up to 64 usable folder patterns. Each pattern can be at most 128 UTF-8 bytes both as written and after lowercasing and collapsing consecutive stars.

**System theme** uses the active desktop icon theme. **Built-in** is the default.

Flea tries per-item overrides, thumbnails, and selected pack assets first. Theme and enabled file-icons plugin icons also take priority over Flea's built-in glyph. When using a theme, Flea tries the exact MIME icon, any enabled file-icons plugin, then generic theme icons. Symlinks keep their built-in mark unless they have an exact path override. The **Per-folder custom icons** switch is off by default and controls the `.directory`, GIO, and exact path overrides together.

## Icon sets through a plugin

The [Icons example plugin](../examples/plugins/README.md#file-icons) draws folder and file icons from an installed Linux icon set without a pack: Omarchy's Papercraft, Papirus, Tela, Colloid, WhiteSur, Adwaita, Breeze, Yaru, Nordzy, Kora or Gruvbox Plus, or any installed theme named in its **Other theme** field, with an accent and a dark or light variant. It uses a set's own color folders when they are installed and otherwise recolors the set's SVG icons into a cache under `$XDG_CACHE_HOME/flea/file-icons/`. Changing its settings redraws the icons in open windows.
