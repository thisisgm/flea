# Flea 0.5.0

- Run Flea on any Linux distribution without Omarchy, using standalone relocatable releases and `packaging/install.sh` on both `x86_64` and `aarch64`, with stable and nightly update channels.
- Follow Omarchy, custom `~/.config/flea/colors.toml`, KDE, GTK and XDG desktop portal colors across both the window and the TUI, with standalone GTK, locale and icon fallbacks when Omarchy is not installed.
- Install Flea with AppStream metadata and `omarchy` as an optional package dependency (#492, @sette7blo).
- Copy files and text to the clipboard on X11 as well as Wayland.
- Use 55% less whole-app idle memory in Grid and 42% less in List (250-image folder), cut idle wakeups by 97% with zero idle CPU, scroll Grid thumbnails with 5x less total CPU including sandboxed workers, and resize floating windows 25% faster with no blank or flicker frames.
- Search large folders with earlier first results, over 2x faster multi-threaded contents search, lower memory use and better ranking, while skipping pseudo and idle automounts (#510, @Alpakinator).
- Copy a search result's path while typing the query (#473, @NicolasDorier).
- Open an optional resizable preview pane in both List and Grid views, sharing one saved width and toggled from the toolbar.
- Select and copy text directly in document previews, and double-click words in the address bar without breaking on multi-byte characters.
- Scroll text, code, Compare and Markdown previews by line height with the wheel and without loading-icon flicker (#488, @atomicol; #525, @peracchi).
- Keep browsing while a Jobs transfer card is running (#398, @MISTERNEGATIVE21; #496, @lbssousa; #501, @kill74).
- Act only on filter-visible selected rows when copying, cutting, carrying or copying paths in a filtered listing (#678, @muellan).
- Keep the list scroll position steady at scrolloff edges (#489, @atomicol).
- Select an unmarked row on mouse press (#506, @MDrueke), honor per-folder `.hidden` files (#491, @ahmedsrea), shade hidden filenames (#500, @filip-spaldon) and align the Trash Name header above row icons (#586, @filip-spaldon).
- Follow hover consistently in context and popup menus regardless of Highlight on hover, and keep Columns folder clicks, dividers and empty-state notices steady without layout jumps.
- Keep Size-sorted order and selection steady, step through Quick Look without jitter, restore scroll after a keypress and read the file picker with higher contrast.
- Keep translucent glass readable with higher icon and chevron contrast, follow the Omarchy 4.6 Glassy opacity rule, tint marked rows with the theme selection fill and expose viewport controls to screen readers.
- Search Settings right after pressing `/` or clearing the query, open Settings search from its header button, and apply Settings and plugin controls live.
- Override built-in keybindings with `replaces`, unbind them with `action = "none"` in `keys.toml`, and pick the Yazi key preset in the TUI (#426, @muellan; #430, @Akuyumu).
- Click parent path segments in the file picker (#354, @dyedfox; #446, @manish0467; #485, @lucaskup), use Ctrl+L from the save dialog filename field (#503, @NicolasDorier) and confirm a multi-file picker selection on double-click (#570, @MDrueke).
- Let plugins draw send-target marks in file menus (#441, @JaxonWright), scope menu actions to folders (#383, @neuromante) and receive settings updates while idle (#493, @JaxonWright).
- Inspect a live window over persistent JSON-RPC sessions on its IPC socket, or query Flea through read-only MCP CLI tools (`flea --mcp`).
- Keep an idle discrete GPU suspended on hybrid laptops when opening a new window or file picker (#664, @wmertens).
- Refuse oversized compressed BigTIFF files cleanly instead of aborting the thumbnail worker (#656, @atsyplenkov).
- Wrap right-to-left filename tips in Grid without crashing (#640, @realazizk) and keep Grid filename tips inside the window (#665, @Synergy1610).
- Open non-image files that carry a generic image icon (#495, @adameq), orient images from EXIF metadata before stripping tags during conversion, and replace Folio cleanly on Omarchy 4.6 via `flea --default` (#429, @rez1-dev).
- Discover and send over LocalSend without opening a terminal and work with LocalSend 1.19 (#504, @ujo4eva; #516, @aduv0000; #521, @dreevelle).
- Bind AirDrop sends to the peer MAC address, listen on port 8770 and restore Wi-Fi after receiving (#459, @Pixel-Minions).
- Retry refused NTFS mounts read-only, refuse FileVault volumes cleanly, and keep the unlock password visibility toggle and Backspace working (#483, #494, @JonathanPitre).
- Upload regular files to MTP devices cleanly (#537, @jvlianodorneles), avoid triggering automounts while reading row info (#486, @hachre), prefer filesystem root mounts over bind mounts (#515, @JonathanPitre; #526, @mecamangeg), keep Network visible in the sidebar when no shares are saved (#529, @zorzysty) and refresh Git status when a repository changes (#487, @muellan; #499, @kill74).

Thanks to @adameq, @aduv0000, @ahmedsrea, @Akuyumu, @Alpakinator, @atomicol, @atsyplenkov, @dreevelle, @dyedfox, @filip-spaldon, @hachre, @JaxonWright, @JonathanPitre, @jvlianodorneles, @kill74, @lbssousa, @lucaskup, @manish0467, @MDrueke, @mecamangeg, @MISTERNEGATIVE21, @muellan, @neuromante, @NicolasDorier, @peracchi, @Pixel-Minions, @realazizk, @rez1-dev, @sette7blo, @Synergy1610, @ujo4eva, @wmertens and @zorzysty.
