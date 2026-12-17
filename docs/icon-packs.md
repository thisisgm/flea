# Custom icons and icon packs

Right-click one item in List, Columns, or Grid and choose **Change Icon...**. Pick a preset or enter a freedesktop icon name or the absolute path to an SVG, PNG, or WebP. **Reset to Default** removes the Flea override and, on writable local folders, the folder's `Icon=` entry.

Flea stores exact absolute path overrides in `$XDG_CONFIG_HOME/flea/custom-icons.toml` (usually `~/.config/flea/custom-icons.toml`). They also work for symlinks, individual files, and read-only or network locations.

```toml
[paths]
"/home/you/Projects" = "folder-code"
"/home/you/Documents/notes.md" = "/home/you/Pictures/note.svg"
```

On writable local folders, **Also save to .directory** shares the icon with other file managers. Flea reads the `Icon` key in the `[Desktop Entry]` section. It accepts theme names, absolute image paths, local `file://` URIs, and relative image paths inside the folder. It also reads GIO's `metadata::custom-icon` and `metadata::custom-icon-name` when the folder has no usable `.directory` icon. To remove a GIO override, use the file manager that set it or clear the attribute with `gio set -t unset`.

## Make a pack

Under **Settings > Display > Icons**, use **Open icons folder** to create and open the icons directory. On first use, Flea adds `example-pack/pack.toml` and a README. Put images and a `pack.toml` manifest in a subdirectory under `$XDG_CONFIG_HOME/flea/icons/`. Reopen Settings to discover new packs.

```toml
name = "My Pack"
author = "Your name"
theme = "Papirus-Dark" # Optional freedesktop icon theme fallback

[folders]
default = "folder.svg"
Projects = "folder-code.svg"

[extensions]
rs = "rust.svg"
md = "markdown.png"

[mime]
"application/pdf" = "pdf.svg"
"video/*" = "video.webp"
```

All asset paths are relative to the pack and must stay inside it. Folder names match exactly first, then case-insensitively, then fall back to `default`. For files, extensions win over MIME types. MIME matches use exact names, aliases, then type wildcards. **System theme** uses the active desktop icon theme. **Built-in** is the default.

Flea tries per-item overrides first, then thumbnails, the selected pack or system theme, any enabled file-icons plugin, and Flea's built-in glyph. Symlinks keep their built-in mark unless they have an exact path override. The **Per-folder custom icons** switch controls the `.directory`, GIO, and exact path overrides together.
