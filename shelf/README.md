# Flea shelf

A drop shelf for the [Omarchy](https://omarchy.org) bar. Files gathered from anywhere are held in
one pile and taken out together, so a copy that spans five folders is one drag rather than five.

The shelf is a bar widget: the mark sits beside its neighbors at all times, dim while the pile is
empty and at full strength while it is holding something. The count is never drawn in the bar
itself; it is in the hover tooltip, in the card and on the screen edge, where nothing competes
with it.

## Requirements

- Omarchy with `omarchy-shell` (the plugin runs inside the shell, not as its own process).
- [Flea](https://github.com/thisisgm/flea), which ships the shelf, writes the pile, and owns the file clipboard.

## Install

The shelf ships inside Flea and is not a separate marketplace package, so there is nothing to clone.
Install Flea, open **Settings > Plugins > Shelf**, and turn on **Shelf** (or turn on **Enable shelf**
under **Settings > Menus**): Flea copies the plugin into `~/.config/omarchy/plugins/` and enables it,
and the mark appears on the bar. Turning the switch off disables it again and leaves the pile where it is.

To toggle the shelf from the keyboard, add this Hyprland binding to `~/.config/hypr/bindings.lua`
(the plugin never writes this file):

```lua
o.bind("SUPER + D", "Drop shelf", "flea shelf toggle")
```

The empty card names that chord once the line is there, and says nothing about it while it is not.

## Settings

| Key | What it does | Default |
|---|---|---|
| `refreshIntervalSec` | how often the pile is re-read when no change has been signaled | 5 |
| `fleaCommand` | the flea that owns the pile, a name on PATH or a path of its own | `flea` |

The pile's file is watched, so a change is drawn as it happens; the interval is what finds the
first item, because a watch cannot fire for a file that does not exist yet.

Every switch is Flea's own, in **Settings > Plugins > Shelf**: the master switch, `Show in bar`,
the edge rail, which capture kinds to list and how many, `Recent downloads`, and the pinned rows.
`Recent downloads` is off by default and lists the newest files from `XDG_DOWNLOAD_DIR`, falling
back to `~/Downloads`, up to the shared `Show` count (one to five, capped at six). This plugin reads
them from Flea's `ui.json` and never writes them, and its manifest keeps only the two technical
values above. With the master off there is no bar mark, no rail, and `Super+D` does nothing, while
the pile is kept.

## Behavior

The rail is four pixels of the middle 60 percent of its edge, drawn only while something is held (a
notch stepped by the pile) and while a drag is over it (the whole region in the accent). It gives up
no space: no window ever shrinks for it. A drop on it is taken the moment it lands; the dwell only
decides whether the card has opened on the way.

The card is an Omarchy panel, hosted the way every other panel is: a click outside it, a focus loss,
`Esc`, or another panel opening closes it. It is one list of sections: the pile, `Pinned`,
`Screenshots & recordings`, and the optional `Downloads`. Each is a one-line row with its mark, name,
and size, with the actions as icon buttons under the last separator (Taildrop's Send is absent on a
machine without Tailscale, LocalSend's send when its CLI is not installed). A row whose file has a
thumbnail in the freedesktop cache draws it in the mark slot instead of the kind mark; the cache is
Flea's own, asked for by path through `flea shelf thumb`, only for the rows the card is drawing and
never while it is closed. A row is also the handle it is carried out by: press it and drag, and the
drag carries the marked rows, or that one row when none are marked. The pointer marks the way Flea's
own listing does: a row's box appears under the pointer and while anything is marked, a click on the
box toggles that row, `Ctrl`+click toggles it too, `Shift`+click takes the range from the last row
clicked, and a plain click clears the marks. An empty shelf says one word, `Empty`.

Double-clicking a row opens a file or reveals a folder in Flea, the same as `Enter`; one click on a
capture adds it to the pile once the double-click time has passed. While the pointer rests on a row its
size text is replaced in place by calm hover buttons for Open, Reveal in Flea, Copy to clipboard, Send
via LocalSend when available, and Move to Trash. The buttons sit edge to edge, at least 24 px a side, so
the name beside them stays readable. Only that row gives them room, so every other name keeps its full
width, and no row changes height. Reveal, LocalSend, and Move to Trash are also in the action
strip, so the keyboard reaches them too. With nothing marked, the strip's Reveal and Move to Trash act on
the cursor row and never on the whole pile. Move to Trash uses the freedesktop Trash, refuses paths that
are empty, relative, the root, home, or carry parent components, and refreshes the pile and the Downloads
section so the trashed row disappears. The card hands over which file each row was listed with, so a file
that has since replaced it at the same path, or behind a folder link that now leads elsewhere, is refused
and stays where it is. The cursor belongs to a file too: rows that move take it along, and when its file
goes away the strip gives up its focus, so `Enter` never lands on a neighbor. A row action waits one double-click after the rows move, so a
second press never lands on the row that slid up. `z` does not cover Move to Trash: restore the item from
Flea's Trash.

LocalSend lists each device it hears, with its address when two share a name, and says while it is still
looking or why it could not. A send draws in the card while it runs, and `Esc` or `Cancel` stops it. The action strip and the card menu each carry a subtle `?` button for the
same shortcuts overview.

The captures are the newest few Omarchy has taken, from the directories its own capture commands
write to (`OMARCHY_SCREENSHOT_DIR`, else `XDG_PICTURES_DIR`, else `~/Pictures`;
`OMARCHY_SCREENRECORD_DIR`, else `XDG_VIDEOS_DIR`, else `~/Videos`), listed before the card's first
frame and re-read every second while it is up. Recent downloads use the same `Show` count and are
listed from `XDG_DOWNLOAD_DIR`, else `~/Downloads`, only while the card is open and on the same
one-second re-read, so a closed shelf runs no Downloads process at all. That re-read looks at the folder
and the few rows it last found, and reads the whole folder only when something was added to it, renamed
or removed. An older file that is written again without any of those shows at the next such change. Capture and download rows
take the actions, selection and drag-out gestures like any other, and `p` pins one. A pinned row is
always there: its drag out is a copy, a move takes the file and the pin follows it, and `x` is what
takes it off the shelf.

## State

`$XDG_STATE_HOME/omarchy/flea-shelf/`, or `~/.local/state/omarchy/flea-shelf/` when that is unset:
`shelf.json` is the pile, `piles.json` the last five it has held, `dests.json` the newest five
transfer destinations, `drags.json` the tokens a drag out carries, `undo.json` the one move `z` can
walk back, `summon.json` the count the keybind writes, and `archives/` the zip archives created
with `a`. The plugin never writes any of them: `flea shelf` does, and the plugin watches. The last answer
about the Downloads folder is `$XDG_RUNTIME_DIR/flea/shelf-downloads`, which is safe to remove.

## Keyboard

| Key | What it does |
|---|---|
| `Super+D` | opens the shelf, or closes it, once you have added the Hyprland bind in [Install](#install) |
| `Esc` | closes the shortcuts card or steps out of the menu or flyout, then closes the card |
| `j` `k` | moves down or up (the arrow keys do the same) |
| `v` | marks the cursor row, and a second `v` unmarks it |
| `Shift+J` `Shift+K` | extends the marked range |
| `Ctrl+A` | marks every row, and a second `Ctrl+A` clears the marks |
| `x` | takes the cursor row off the shelf (the file is untouched) |
| `Enter` | opens the file, or reveals the folder in Flea |
| `Tab` | jumps to the action buttons, and back; the arrows walk them and `Enter` runs one |
| `m` `c` | moves or copies the chosen rows, or the whole pile, to a folder |
| `a` | zips them into one archive, which lands on the shelf |
| `t` | sends them with Taildrop when Tailscale is installed |
| `p` | pins the chosen rows, or the cursor row, and unpins a pinned one |
| `y` | copies them to the clipboard: a chat app or a file manager pastes the files, a terminal or a text field their paths |
| `1` to `9` | takes that destination or that peer in a flyout |
| `Shift+X` | clears the shelf, and saves it as the last pile |
| `z` | undoes the last move, or brings the last cleared pile back, whichever happened later |
| `1` to `5` | takes that pile back in the menu |
| `?` | toggles the keyboard shortcuts overview inside the shelf card |
| right click | on the bar mark: brings back the last pile you cleared; on the card: opens its menu |

While an action runs, the card is its transfer surface and `Esc` cancels it rather than closing the
card. Every file action but Pin, Reveal, and Move to Trash is chosen-or-whole: with rows chosen it takes
those, with none chosen it takes the pile, and the card's own line says which while a subset is being chosen.

An action's tooltip names its key, and only while Flea's keyboard-hints setting is on: the strip
draws no legend of its own, and this table is the map.

## Uninstall

Turn **Shelf** off in **Settings > Plugins > Shelf** (or **Enable shelf** under **Settings > Menus**).
To remove the installed plugin copy and shelf state as well, move out any zip archives you want to
keep from `archives/` first, then run:

```bash
omarchy plugin remove io.github.thisisgm.flea-shelf
rm -rf "${XDG_STATE_HOME:-$HOME/.local/state}/omarchy/flea-shelf"
```

That directory holds the pile state, drag tokens, and `archives/` (any zip files created with `a`),
so removing it empties the shelf and deletes any archives left inside `archives/`. Flea and the
original files referenced by the shelf are untouched.

## Files

The plugin's files:

| Piece | What it is |
|---|---|
| `manifest.json` | the plugin the shell loads, one bar widget and its settings |
| `Panel.qml` | the bar presence, and the card hosted in the shell's own popup host |
| `ShelfService.qml` | the only thing that touches the outside world: the pile's file and `flea shelf` |
| `Model.js` | pure functions, no QML imports: what the file's bytes mean |
| `Summon.js` | shared summon-ring coordinator so one toggle closes any open card or opens one monitor |
| `SummonDoc.js` | pure `summon.json` schema validation and rollover parity math shared by `Summon.js` |
| `SummonConfirm.qml` | fresh ordered `summon.json` reader that confirms ambiguous sequence transitions |
| `ShelfCard.qml` | the card: the pile, the pins, the captures and downloads as one list of rows |
| `ShelfMenu.qml` | the card's own menu: the last five piles, and the way back to one |
| `ShelfRail.qml` | the screen edge you throw a drag at, and the notch that says what is held |
| `ShelfActions.qml` | the doing half: every action, what it says, and the rows a flyout offers |
| `ShelfCall.qml` | one `flea shelf` run, answered once its exit and its text are all in |
| `ShelfHold.qml` | the wait that keeps a second press off the row that slid under it |
| `ShelfFlyout.qml` | one flyout, two verbs and the send: places and peers, numbered |
| `ShelfRun.qml` | the transfer surface while an action runs, and its cancel |
| `Run.js` | pure functions again: the running line, and the sentence each action lands with |
| `ShelfActionButton.qml` | an Omarchy panel action button with the shelf's icon |
| `ShelfRow.qml` | one row of the card: its group's separator and header, then the row itself |
| `ShelfRowActions.qml` | the calm on-hover actions on the right of a row |
| `ShelfBody.qml` | the popup body: card, menu, flyout, and shortcuts overview |
| `ShelfHelp.qml` | the `?` keyboard shortcuts overview card |
| `ShelfIdentities.qml` | which file each row of the pile stands for, asked while the card draws it |
| `ShelfDownloads.qml` | the recent Downloads listing, asked only while the card is open |
| `Help.js` | the shortcuts card's pure rows and `?` toggle |
| `RowActions.js` | the hover action list, its pure dispatch, and what the strip acts on |
| `Exact.js` | how a name that is not UTF-8 is drawn and handed to `flea shelf` |
| `Rows.js` | whether two listings say the same thing, and where the cursor belongs in a new one |
| `Listed.js` | the identity a row was listed with, and what Move to Trash hands over |
| `ShelfGlyph.qml` | one icon glyph drawn in Flea's monochrome style |
| `ShelfCheck.qml` | the box a row is marked with, filled rather than tinted |
| `ShelfTailscaleMark.qml` | Tailscale's own mark, because Send is Taildrop |
| `ShelfLocalSendMark.qml` | LocalSend's own mark, for its hover and strip action |
| `FleaShelfMark.qml` | Flea's own logo mark |

## Support

If this saved you an afternoon, you can
[sponsor me on GitHub](https://github.com/sponsors/thisisgm) or
[buy me a coffee](https://buymeacoffee.com/thisisgm).

## License

[MIT](https://github.com/thisisgm/flea/blob/main/LICENSE).
