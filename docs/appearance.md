# Appearance and desktop behavior

## Transparency

Flea follows Omarchy's Window Transparency setting (`Trigger > Appearance > Window Transparency`).
To override Flea's own background alpha (`0` to `1`), add a `[flea]` section to a theme's
`shell.toml`, or to `~/.config/omarchy/shell.toml` to apply across every theme:

```toml
[flea]
background-alpha = 0.34
```

## Desktop colors

Flea follows Omarchy's active theme when Omarchy's theme state (`~/.local/state/omarchy/`) is
present. When that directory is absent (0.4.4 and later), both the GUI and TUI check theme
sources in this order:

1. `$XDG_CONFIG_HOME/flea/colors.toml` (default `~/.config/flea/colors.toml`), written in Omarchy's
   palette format. Flea reloads it live while open.
2. KDE or GTK desktop colors when available.
3. The XDG desktop portal's light, dark, accent, and high-contrast appearance settings (the GUI
   reads the portal live and caches it in `$XDG_STATE_HOME/flea/portal-appearance` for the TUI).

## Drag and drop

Dragging moves files within the same device and copies them across devices:

- Hold `Ctrl` to force copy.
- Hold `Shift` to force move.
- Hold `Ctrl+Shift` to create a link.
- Drop files onto **Trash** in the sidebar to trash them (`z` undoes).
- Drag a file into a terminal to paste its path.
- Send files to the [Omarchy bar shelf](../shelf/README.md) from any menu to drag them into other
  apps or pin files you reuse.
