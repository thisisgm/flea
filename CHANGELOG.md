# Changelog

All notable changes to Flea are documented here. Releases before 0.3.8 (`v0.1.0` through `v0.3.7`)
are archived on [GitHub Releases](https://github.com/thisisgm/flea/releases).

## [Unreleased]

- An idle backend uses less memory before the first folder opens (#1110, @Jordan-Hall).
- The active toolbar view icon highlights in foreground ink at rest, with no surrounding plate.
- Empty Trash, deleting from Trash, and restoring from Trash now work on rclone and other FUSE mounts that change file numbers on rename (#1107, @tutankamon96).
- MIME type, file icon and alias tables use less memory, and common file names match their types faster (#1098, @Jordan-Hall).
- Content search processes ripgrep results faster by reading the fields it needs directly and computing each path's ranking keys once (#1100, @Jordan-Hall).
- Large folders sort by size faster in the terminal, and cached file stats take less work to reorder (#1111, @Jordan-Hall).
- Trash, permanent delete, Duplicate, Paste as links and permission changes on several files work beside a running copy, move, archive or send job when they touch none of its files, instead of being refused until it ends. One of them runs at a time, and Undo and Redo still wait for the job (#1080, @filip-spaldon).
- Press `i` in Quick Look to show the filename, size, modified time, and available dimensions, duration, page count, or kind. Left and Right step through ordinary file previews in the window and terminal. In terminal Quick Look, Up, Down, `j`, `k`, and the wheel scroll text. Space activates the focused PDF control or plays and pauses media (#1078, @muellan).
- Escape leaves running jobs alone. Cancel in the Jobs card and Stop running operation in the Command Palette ask before stopping an operation, with Keep running selected by default (#496, @filip-spaldon).
- Unrelated file and folder changes within the search scope keep your selection and scroll position in place during settled name searches, including searches that combine tags and text. This also applies to hidden folders like `.cache` when hidden files are shown.
- Undo of a bulk rename that swaps names first checks that no file is missing or was replaced and that every name it needs is free, and otherwise changes nothing. If it still stops halfway, or on sshfs, mergerfs, rclone and other FUSE drives, where it works as it did, the message names the files that may be left under a hidden name.
- In the Commander key preset, Alt+Left and Alt+Right focus the left and the right list of the Dual pane from the lists, the sidebar, the path bar, the tab strip and Trash, and Ctrl+Left or Ctrl+Right opens this pane's folder in the other pane. Outside the Dual pane Ctrl+Left and Ctrl+Right still close and open folders in place. The three actions can be bound in every preset, and your own bindings of these keys stay (#1044, @Woogy7).
- A folder on your own disk opens, sorts and scrolls while a server that is linked or mounted inside it is silent: usually after half a second the folder shows without the facts of the rows on that server, and they fill in by themselves when it answers. Before, such a folder held the whole window until the server came back. In the terminal view, leaving a refreshed name search of a silent server no longer waits up to 5 seconds.
- Undo of a Replace on a server also works when a file with the same name was replaced and brought back before. Until now such an Undo stopped with "No such file or directory" and left the old file in the Trash.
- Sending with AirDrop from a server that stopped answering now says that the server is not responding instead of asking you to reopen the menu, Cancel answers at once instead of after about 4 seconds, and Retry sends every file.
- Undo and Redo of renames, moves, new folders and Trash work on sshfs after the system has forgotten the files, and Undo of a bulk rename that swaps names works there too. Before, they stopped with "the moved item was replaced" although nothing had changed.
- Sending with Taildrop or LocalSend from a server that stopped answering now ends after 5 seconds of silence and says that the server is not responding. Retry sends every file once the server is back, and Cancel answers at once. Before, the send hung before its program started: LocalSend ignored Cancel, and Taildrop answered it after about 4 seconds with a wrong message.
- Undo of renames and moves on an sshfs share takes about an eighth less time (50 files at 40 ms: 18.4 to 16.0 seconds).
- Renaming many files at once is faster on NFS and sshfs shares and on NTFS disks. Folders on a server are still renamed one at a time.
- Pasting a picture into an SMB share opened as Anonymous works instead of failing with "Permission denied", and on sshfs a pasted picture or link no longer leaves a hidden `.flea-private-` folder with a second copy behind.
- Converting photos, PDFs and office files in an sshfs, SMB or SFTP folder is faster, because the work happens on the local disk. While Flea checks or reads the files, a server that goes silent no longer holds the conversion: Cancel answers at once, and without it photos and PDFs end with a message after about 15 seconds. Sending the finished result to the server has no such limit yet.
- Dragging thousands of files over Flea from a program that sends them both as links and as plain text, as GTK programs do, no longer freezes the window at each folder under the pointer: 10,000 files take about 1 ms instead of 70 or more.
- Choosing many files on a server in the file chooser is much faster (50 files on an SMB share 40 ms away take 0.5 seconds instead of 28), and a server that stopped answering ends the choice with a message instead of blocking every later one.
- With Omarchy's Glassy mode on, Flea waits up to 0.35 seconds for Hyprland's answer before it opens the first window. When Hyprland applies its rule in that time, the window no longer changes its opacity right after it appears.
- Moving files on an NFS mount to the Trash is about 8x faster (10 files at 40 ms round trip: 14.5 s to 1.7 s), and Undo works again when that Trash holds hundreds of files.
- Copying many small files to or from a server asks it less for each file: 50 files at 40 ms take 40 to 50 percent less time on desktop SMB shares, a third less from sshfs, and 6 to 20 percent less on NFS and desktop SFTP. On NFS a copied file closes before it takes its name, so the server keeps no hidden .nfs file for it.
- Dragging a large selection, more files than the few hundred rows Flea keeps in the window, now works: other programs get every file instead of refusing the drop, and folders, the sidebar and other Flea windows take it too.
- On x86-64 a new window draws one practice drag picture in the background instead of six, which saves some processor time a second after it opens, and the helper program is about 400 KB smaller.
- Quick Look opens large 3D printing models: `.3mf` and `.amf` files above about 660,000 triangles (`.amf` above about 150,000) failed with "XML structure exceeds its bound", and smaller ones now need about a quarter of the memory. A 3D file that needs more memory than its reader may use is now called too large, and its thumbnail is no longer tried again and again.
- Printing or converting many files no longer pauses up to 20 ms after each tool ends, and a printer with a very long option list (over 64 KiB) works instead of failing with "the tool returned too much output".
- Copying large files from an NFS server now reads up to the mount's block size (up to 4 MiB) instead of 256 KiB at a time, cutting a 64 MiB copy at 40 ms round trip from about 5.9 s to 1.7 s.
- Renaming a file on an NFS share, alone, in bulk or by Undo, asks the server before it removes the old name, so a newer file that another computer saved there before that moment is kept. When the server cannot confirm which file has the name, the rename stops, leaves both names and says so.
- Undo on an NFS or sshfs share, and moving files off one, ask the server before they delete a file so they can keep newer files that another computer saved there. Before, they trusted what this computer remembered, which could be seconds old. A save between the last lookup and removal can still be lost. On sshfs, a replacement with the same length and timestamp second still looks unchanged. Inside a copied folder, a replacement from the same second can be lost even if its length differs. When moving files off sshfs, the lookup may still miss changes to another server user's file or to a link replaced in the last 20 seconds if either version belongs to another server user.
- Fixed a crash or hang while Flea was reporting that it cannot start, for example because it cannot reach the display or its working folder was deleted.
- Moving the pointer quickly across rows, flicking the scroll wheel or typing fast in the filter no longer redraws the still window at full refresh rate for an extra second afterwards.
- In the terminal, Ctrl+J jumps in every key preset, previews stop drawing at exit, Trash and file-open failures explain what went wrong, and focused filenames stay readable. Folder size can show item counts, Go to folder sees newly added favourites, success clears the last operation error, and the delete warning wraps at word boundaries. Command-line help lists `flea mcp`. In the Windows terminal preset, Alt+Enter opens Properties and Ctrl+H shows hidden files when the terminal distinguishes it from Backspace. The other presets keep legacy Backspace navigation.
- The command palette now offers Make Executable and Compare when they apply, and can send to Taildrop and AirDrop peers.
- The command palette now sizes itself to its results and keeps the search field in place while you type.
- Taildrop and AirDrop refuse replaced files from a stale menu. Opening the palette lets an Open With launch finish, and an idle palette asks each plugin for devices once.
- Number keys switch tabs while Trash is open, and Ctrl+N opens a new window there.
- Opening the right-click menu or the command palette no longer stops a permanent delete that is still running.
- When the device highlighted in the command palette goes away, no row stays highlighted, so Enter cannot send the file to the next device.
- Existing window bindings take precedence over the new defaults for Jump, its match commands and Command Palette. Copy To and Move To give way to new input, Rename and menus keep early keystrokes, and holding a view shortcut on Wayland switches the view once. The command palette supports word deletion and undo, exposes its results and their availability to screen readers, and toggles Dual pane like the shortcut. Up and Down step through matches in the jump field.
- Moving many files to the Trash is about 3x faster, and tags in the right-click menu on many files show 6x to 9x faster: the links of a folder are followed once, not once for every file in it.
- Copying many freshly written small files (up to 64 KiB) on XFS and Btrfs streams them instead of waiting for per-file clone flushes, while saved and cold files still clone and share space.
- Copying, moving or merging thousands of files over existing ones with Replace no longer slows with the square of their number.
- Columns gives file names the room of the sizes and item counts in narrow tiles, where names were cut to a few letters. A wider window always shows the sizes and counts, and a count that does not fit with its word shows the number alone.
- Quick Look shows the faces of 3D models apart in themes with near-black text, where a model was close to a single dark shape, and G-code paths change tone there too. Colors set by the file stay as they are.
- The List preview divider uses the same subtle line as Columns and highlights when you hover or drag it.
- Name search in a large folder on an SMB, SFTP or WebDAV share finds every file; names past about the first 800 were left out without a word.
- Thumbnails of camera RAW files appear 1.8x to 2.2x faster on desktop SMB shares at 40 ms for tested Nikon and Sony files (up to 4.5x on synthetic DNGs, and about 2x faster locally with a quarter of the memory). Quick Look still shows the largest picture in the file.
- Open in a saved network Favorite's right-click menu opens the share, connecting first when needed.
- The status bar counts the jobs, in the error colour once only failed ones remain. Click the count to fold or reopen the Jobs card.
- New folders, new files and renames work elsewhere while a copy, archive or Trash batch runs, instead of being refused until it ends.
- Folders open at once while Flea waits for the thumbnail of a linked picture on a server that stopped answering; before, everything waited up to 5 seconds.
- A file created or deleted anywhere under an open file-name search no longer makes Flea rank and copy every match: with 300,000 matches the window follows the change in about 40 ms instead of 640 ms, and the pause shortly after a broad search is gone.
- At startup, the sidebar sections below Devices wait up to 0.8 seconds for the first answers about drives, phones and network places, so an answer in that time no longer moves them under the pointer. A later answer still can.
- Searching names with accents, brackets, or Cyrillic, Chinese and Japanese letters is as fast in large folders as a plain search.
- Uploads and large downloads on desktop-mounted SFTP shares, and copies both ways on desktop-mounted SMB shares, are much faster when the link has a delay. Uploading 10 MiB to an SFTP server 40 ms away takes about 1.2 seconds instead of 15. A stopped upload no longer leaves a half-written file under its real name.
- A new folder, rename, tag, small copy, undo or redo after a large move no longer waits for the whole undo history to be parsed and rendered again: with a 27 MiB history a new folder answers in about 30 ms instead of about 500 ms.
- Files with very long names (more than 245 bytes, about 80 Chinese or 120 Cyrillic letters) move to the Trash everywhere, and Undo and Restore bring the full name back. Before, it failed on some drives, and in the home folder Undo failed.
- Multi-sheet `.xlsx` and `.ods` workbooks open much faster in the preview: sheet order is read from the workbook XML so LibreOffice runs once instead of once per sheet when sheet names match directly (legacy `.xls` workbooks and renamed sheets still fall back to per-sheet runs).
- A folder that waits for a server that stopped answering no longer holds up menus, new files and other work in local folders, and quitting stops waiting for that server after 1 second.
- When a server drops while Flea sorts or scrolls one of its folders, local folders and other tabs in that pane keep working instead of freezing for up to 15 seconds.
- Scrolling or sorting an sshfs folder opened more than 20 seconds ago reads the folder once instead of asking the server about every file, and a slow but healthy server no longer fails with "is not responding" while it still answers.
- On NFS and sshfs, Replace is faster in a folder that is not open, and for files of at least 16 MiB in the open folder: the old file goes to the Trash of the share, so its bytes stay on the server. Delete and Replace give Trash entries there unique names.
- Opening or closing a folder in place in List view no longer slows with the square of the folders already open or with their depth: one request and one mount table are read for the whole listing, and each row is written once.
- Adding, pinning, unpinning or dropping thousands of files on the shelf no longer slows with the square of their number: 10,000 files are added in about 25 ms instead of 590.
- A large folder that another program keeps writing to no longer keeps the processor busy, and a hidden window waits until you see it again.
- Connect to Server can remember an SMB password in the system keyring (off by default), and a saved SMB login reconnects from the keyring without asking (#425, @chrisonline).
- Sending with rclone now works with rclone releases older than 1.72, such as Debian's 1.60.1. Before, every send with them failed.
- Quick Look adds an opt-in setting under Settings > Preview > Quick Look (`preview.nameBar`, off by default) to show the standard file name header bar over pictures, video, and audio while fitting the media cleanly below it (#523, @MDrueke).
- The terminal has Fuzzy Jump: `;` or Ctrl+J moves the cursor to the best match for what you type while every row and mark stays in place, Up and Down step through the matches, Enter keeps the jump so `n` and `N` cycle, and Escape clears it (#984, @manish0467).
- Info on thousands of selected files opens at once: 10,000 files take 14 ms instead of 450.
- Scrolling through a code or JSON preview keeps the coloured part of the open file instead of colouring it again from line 1 at every step.
- `flea ipc`, `flea --action` and the MCP bridge reach open windows again. Carry between two windows works again too, and a tab moved to another window no longer stays in the old one as well.
- Sorting an outline listing by date, created or size reads small groups on one thread and shares one metadata pass across open folders, so many expanded folders no longer start threads per folder.
- Permanent delete and Trash delete on sshfs and other mounts without `RENAME_NOREPLACE` now claim files into their private quarantine with flagless `renameat` instead of hard-link and unlink, so held handles and FUSE inodes stay intact instead of refusing every file as changed.
- Tag search (`tag:...`) over sshfs and other remote mounts that do not support file tags now stops after the first refusal instead of probing every file and timing out, while keeping per-file reads intact on local and layered mounts. On remote mounts that support tags, reads run a few at a time, wait only on silence rather than total time, and mark the search partial when a mount stops answering or returns transport errors.
- Right-click menus on desktop-mounted SMB, SFTP, FTP, NFS, and MTP folders open from the folder list instead of asking the server about each file, and Open With does the same for files whose names settle their type.
- Starting a name search in a folder on a server that went silent no longer freezes opening local folders for 5 seconds.
- Copying many selected files no longer keeps every one of them in memory for undo, and undo and redo now also work after a copy of 50,000 or 200,000 selected files.
- While a Custom Action runs, new folder, new file and rename work in every folder it does not use. They used to be refused everywhere until the command ended.
- When a server drops while its content search results are open, local folders open at once instead of waiting for it, and a slow server that still answers no longer fails a size or date sort of the results after 15 seconds.
- A saved SMB server that is already mounted opens its shares instead of reporting a failure (#425).
- Combining photos into one picture is up to 13 times faster (three photos of 12 megapixels: 1.1 seconds instead of 15), and 45 large photos beside a smaller one no longer fail with cache resources exhausted.
- Converting one photo to HEIC uses all processor cores and is about 5x faster, two or three photos at once are 2x to 3x faster, and photos of 48 and 60 megapixels no longer fail.
- The preview of a font on a server appears 4 to 15 times sooner. Large fonts that used to fail there now show.
- On X11, a held key counts as one press: holding `d` no longer moves the file to the Trash as if you had pressed it twice.
- Folders of a mounted network share sort at once and open a little faster, and a reload no longer hangs when the server drops.
- Add Settings > Places > "Show only physical devices" (`places.physicalOnly`, off by default) to hide mounted loop and virtual block devices (such as ISO images, NBD, RBD, and zram volumes) from the sidebar and chooser rail while keeping physical drives, mapped physical volumes, and release notifications intact (#531, @muellan).
- Expose all file, folder, archive, copy/paste link, sort, filter, tag, selection, share, and Trash commands as first-class bindable actions in `keys.toml` and the Keyboard Shortcuts editor (unbound by default so existing presets stay unchanged), with full selection and context eligibility guards (#870, @muellan).
- Choose between recursive total size and 1st-level child item counts for directories in Settings > View > Folder size (`folderSize`), skipping recursive directory walks completely when item-count mode is active (#533, @avdept).
- Cancel ends a copy waiting for its first look at a selected item on a silent server. A copy from a responsive source can then use the same destination. The same holds for a move until its first item lands. After that, a cancelled move finishes the landed items first and may wait for the server. Once four size counts are in progress on a source mount, another copy shows no total.
- If the final lookup after a server rename fails, Flea offers Undo only after a fresh lookup confirms the same item. FUSE drives such as SSHFS and GVfs can report the same identity for a replacement, so Flea reports that the rename cannot be undone and leaves the new name in place.
- Press `e` in Quick Look to expand any file kind (pictures, video, audio, text, code, Markdown, PDF, archives, office documents, and 3D/DXF models) to fill the whole window and press `e` again to toggle back, or turn on Settings > Preview > Quick Look > Open expanded (`preview.quickLookExpanded`) to open every Quick Look card expanded (#517, @MDrueke).
- Replacing files on a second disk with a Linux filesystem such as ext4, XFS or Btrfs moves the old ones into the Trash of that disk. They were copied into the home Trash, which could fill the home disk, or moved one by one.
- Restoring up to 15 files from the Trash on Btrfs, and any number on ext4, no longer waits for another program that writes to the same disk.
- Fix a backend crash when sorting by extension with folders first off in a mixed folder; folders now sort before files ascending and after files descending.
- Flea can be built with Nix again.
- Name search in SMB, WebDAV and SFTP folders the desktop mounted reads several folders at once and shows results without asking the server for each one again.
- Add the Commander keybinding preset beside Default, Vim, Mac, and Windows in Settings > Keys (Default plus `F5` Copy to other pane, `F6` Move to other pane, `F7` New folder, and `F8` Move to Trash, while keeping `F3` Dual pane, `F4` Autofit columns, `Space` Quick Look, and `Ctrl+R` Reload), along with bindable `copyToOther` and `moveToOther` actions that open the Copy To / Move To card pre-filled with the opposite pane's path in Dual Pane or the current folder otherwise (#532, @Woogy7).
- Sending many files to a cloud or SFTP remote through rclone is much faster: 50 small files to a server at 40 ms take 11 seconds instead of 93. Progress, retry and error lines still name each file.
- Sorting a large folder by kind or extension, grouping it by kind, or listing it with folders among the files is several times faster, with the same order as before.
- Large folders sort faster by name, kind, size, or date when many entries share a sort key (#1099, @Jordan-Hall).
- Local folders still open when a server stops answering, even if another mount has a name that is not valid UTF-8.
- Pasting or merging many files onto an sshfs, SFTP or SMB share checks the target folder once instead of asking the server about every file, and a server that stops answering no longer hangs the conflict check.
- Show file and folder status emblem overlays from `user.sync.status` extended attributes and the new viewport-batched `emblems` plugin kind (`synced`, `syncing`, `partial`, `conflict`, `excluded`, `shared`, `error`, `locked`) across List, Grid, and Columns, with plugin-over-xattr precedence, live invalidation events, and Settings > View > Layout controls for badge corner placement (`emblemCorner`) and max badges per item (`emblemMaxCount`) (#275, @gameticharles, @javagaba).
- Rename file tags inline from sidebar tag rows (context menu Rename or `F2`, clear to restore default) or in Settings > Places > Tag Names with reset-to-default support, storing optional display names in `tagNames` while keeping on-disk `user.xdg.tags` keys immutable (#340, @agworkgit).
- Pin a filter with `Shift+Enter` or the pin in the filter strip: `Esc` in the file list then clears marks and closes overlays without clearing the filter, until you unpin it, press `/`, or open another folder. The `x` beside the pin clears any filter with one click (#452, @muellan).
- Add non-filtering fuzzy jump (`;` or `Ctrl+J`) alongside `/` filter, keeping all rows and multi-selection intact while highlighting matches in place and cycling with `n` / `N` (#329, @muellan).
- Sorting a folder of 1,000 files by size or date on an NFS mount 40 ms away is about 15x faster, and turning the order round or switching between the two columns right after is instant on every kind of share.
- Favorites can be removed, moved and renamed however long the list is; past about 1,450 of them every edit except adding failed.
- Select all, restore and the size summary in the Trash read many items at a time instead of starting a helper program for each one, so large selections finish several times sooner.
- Extracting a large .tar.xz archive uses all processor cores and is about 3x faster, and Quick Look lists .tar.xz and .txz archives that used to time out.
- Compressing to .tar.xz and .tar.zst uses up to 8 processor cores: a 124 MB folder to .tar.xz takes 13 seconds instead of 53.
- More than about 30 photos can go into one PDF again, and the pages are made side by side: 60 photos take about 4 seconds.
- Apps can save several files through Flea's file chooser, which picks a free name when a name is already taken.
- Thumbnails of SVG and PDF files appear faster: the thumbnail tools can use the system font cache instead of scanning every font for each file.
- Moving many files to Trash on an sshfs folder is much faster and no longer stops after 10 seconds; a server that stops answering is reported instead of freezing the app.
- Delete permanently from the menu is several times faster for 64 files or more: every 64 files now share the waits for the disk, where each file had six of its own.
- Delete permanently now works on Windows (SMB) shares that let guests in: it used to stop with "permission denied" and left every item in place.
- Network lists NAS shares the system mounts under `/run/media`, and keeps a row for an idle `x-systemd.automount` or `x-gvfs-show` share from `/etc/fstab`. Opening an automount's row mounts it; an `x-gvfs-show` share without an automount opens its local folder and mounts nothing. A linked `/etc/fstab`, as on NixOS, is read too. `x-gvfs-name` names the row and `x-gvfs-hide` hides it.
- A server folder reached through a link, such as `~/nas` to `/mnt/nas`, no longer freezes Flea when the server stops answering, and ejecting sees the files in use there.
- Scrolling through a large CSV, TSV or spreadsheet preview stays smooth to the end and no longer uses more memory with every page.
- Searching file contents no longer fails or fills memory when a folder holds a file with one very long line, such as minified code: a line over 4 KiB shows the text around its match.
- Open the Command Palette with `Ctrl+Shift+P` across all keymap presets to fuzzy-search and run bound and unbound commands, context-menu actions, places, and recent files with live right-aligned shortcut keycaps, `Up`/`Down` and `Ctrl+N`/`Ctrl+P` navigation, and selection-aware eligibility guards; `?` continues opening Keyboard Shortcuts (#328, @muellan, @jgarza9788).
- Network's + lists nearby hosts by default, also finds NAS servers through GVFS (`gio list network://`) when `avahi-browse` is missing, and accepts host names with an underscore. Existing installs are switched on once; setting `places.nearbyHosts` to `false` afterwards keeps it off.
- An open search no longer uses the processor while other programs write files it does not show: only rows on screen are read again, and many new or removed names in a row are shown at most once a second.
- Extracting many small archives is about 4x faster: each one no longer waits up to 60 ms after the archive tool has finished.
- The preview of a .zip reads the list at its end instead of scanning the whole file, so local zips show their names at once and large ones on a server finish within seconds instead of giving up after two seconds. Previews of other archives and of fonts no longer wait 50 ms for nothing.
- Show a compact Copy, Move, or Link badge beside the drag visual while dragging files, updating live with `Ctrl`, `Shift`, `Ctrl+Shift`, and the hovered drop target to match the status bar (#453, @muellan).
- Send via Tailscale and Send via LocalSend now share one transfer card with a Cancel button: it opens at once for 10 MiB or more and after half a second for anything smaller, so quick sends only leave their receipt in the status bar. Several files sent to a Tailscale device go out as one transfer.
- Right click, Properties, Open With and the permanent delete review on a remote server that stopped answering no longer hold the menus of other folders.
- Scrolling down a name search with hundreds of thousands of matches no longer stops for up to half a second at every new page.
- The file picker's Places sidebar scrolls to keep the keyboard cursor in view when its places overflow the dialog, and the mouse wheel still scrolls it freely (#880, @prodehghan).
- Opening more than about 10,000 selected files in an application works; they go in as few parts as the system allows, in order. Scripts and LocalSend say that the list is too long, before anything starts.
- Add an opt-in Show drive usage toggle in Settings > Places (off by default) that draws a thin rounded storage usage bar beneath mounted drive names with a muted percentage and a warning tint at 90% or above, reading mount usage off the UI thread on enable and device refresh without idle polling (#421, @8uff3r, @S4kred).
- The Save dialog's name field and New Folder's take `Ctrl+Backspace` and `Ctrl+Delete` to erase a word, `Ctrl+Z` to undo, and `Ctrl+Shift+Z` or `Ctrl+Y` to redo. Redo also works in inline rename, dialog fields and the path bar, which erases by word too. With the Vim key preset, `Esc` in the Save name switches to Normal mode (`b`, `w`, `e`, `x`, `dw`, `cw`, `dd`, `u`, `Ctrl+R` and more), and a second `Esc` cancels the dialog; the footer says which one `Esc` does next. Text from an input method now undoes in one step on Wayland (#881, @prodehghan).
- Redo works again after a bulk rename that swaps, rotates or chains names, such as `a` to `b` and `b` to `a`. It used to stop with "item not found".
- Renaming many files at once is about 5 times faster: 10,000 files take 0.2 seconds instead of 1.0.
- Converting many pictures or PDF pages works on several at once: 24 photos to WebP take 3 seconds instead of 21 on 8 cores, with the same files and order.
- Delete permanently and Empty Trash now remove trashed folders that contain read-only folders you own, instead of stopping partway with a permission error (#878, @IHosseini083).
- Undoing a large or remote operation now runs off the request loop so browsing other folders stays responsive while the undo finishes.
- Compressing more than about 8,900 selected files works; it failed before the archive tool started.
- Moving a folder into a folder of the same name on another drive, and undoing a move between drives, is up to 15 times faster with many files.
- Open the context menu faster over a large selection: Open With no longer starts a `gio` process for every 256 files whose names already settle their type.
- Browse Places and saved Favorites in the terminal interface (`flea --tui`) with `b`, `Ctrl+B`, or `g p` (in the yazi preset): navigate Home, Downloads, Trash, your shared Favorites from `ui.json`, mounted Network shares, and mounted Devices with `Up`/`Down` or `j`/`k`, open with `Enter`, or press `Esc` to close without moving the cursor (#386, @brianblakely).
- Moving 100,000 or more files to Trash at once no longer ends with "the backend sent a line this build cannot read", and the move uses far less memory.
- Tagging more than about a thousand selected files from the context menu works; it failed with "too many files are open".
- Moving the cursor over zip files no longer freezes Flea on a slow or dropped server, and no longer starts a program for every zip.
- A new file, new folder, permission change, bulk rename, tag change, paste or link on a server that stopped answering no longer freezes local folders.
- Stop the listing watch reader thread and close its inotify descriptor when a backend watch drops, preventing inotify instance leaks across backend lifetimes.
- The file dialog filters a large folder faster when the filter has many patterns: 100,000 files against 67 patterns take about 20 ms instead of 100.

### Added

- On desktops that draw no titlebar for Flea, such as GNOME on Wayland, the toolbar shows Minimize, Maximize, Fullscreen and Close buttons on the side and in the order the desktop uses, and a double click on the empty toolbar maximizes the window. Settings > Display > Window controls offers Automatic, Always and Never; Always adds Omarchy and tiling desktops, and a titlebar the desktop draws always wins. By default Omarchy, tiling desktops and every window with a titlebar look as before. `F11` toggles fullscreen, and minimize, maximize and close can be bound in Settings > Keys and run from the Command Palette (#1094, @danielaraujovas560-web).
- Fold any titled sidebar section by clicking its title, or with Left on the keyboard: Enter, Space and Left fold it, Right opens it, and Up, Down, `j` and `k` move between titles. The Command Palette and tab icons still find the places inside a folded section (#1093, @jwkicklighter).

### Fixed

- In the file chooser, folder changes keep the focused item, scroll position, and typed filter in List and Grid.
- The toolbar, the tabs, the sidebar and the status bar stay exactly where they are when a pane shows Trash, a disk image to flash or the shares of a server, in one pane and in Dual pane. Back in the toolbar leaves these views, their own Back and Up buttons are gone, and switching tabs closes them unless a disk image is being written. Their rows line up with the folder listing at every text size (#1072, @filip-spaldon).
- At large text sizes and in small windows, a long name search no longer runs over the match count or the way out, the jump list under the path stays clear of the status bar and of the file chooser's buttons, and the Jobs card stays above an open error detail. A filter in one half of the Dual pane no longer shortens the other, and going from its last row to Columns no longer leaves a gap under that row. At small text sizes the file chooser's toolbar buttons stay large enough to click.
- New Folder and New File use the focused folder in List view when folders are open in place (#1084, @muellan).
- Local hidden-file activity stays out of list and column refreshes when hidden files are off. Network folders can refresh when a hidden file is added or removed. A folder watched by both the list and columns refreshes once and leaves cleanly when moved or unmounted.
- Name search keeps its current rows when only watch coverage changes. Copies and redo refresh search results once, and contents search follows edits, copies and removal of its folder.
- Forgetting a pinned Shelf item leaves the state file untouched. Moving a pinned item updates its reference in one write.
- Compress places archives beside the selected files in expanded folders and search results, including password-protected archives (#1079, @muellan).
- When Undo stops because a name is taken, a drive is full or a folder is unavailable, it reports how many items went back and keeps the rest for another try. If that try makes no progress, the next Undo reaches the older operation.
- A successful file open clears the terminal footer error that was visible when the open started. Failures reported during the open stay visible.
- The folder filter keeps matching files whose names contain `*`, so `a*.txt` shows `a*b.txt`.
- The sidebar keeps watching for network mounts when their runtime folders appear during startup.
- Interrupted Trash deletes and restores on rclone and other FUSE drives recover after the drive was mounted again or gave the moved items new file numbers, and read-only folders get their permissions back (#1095, @MDrueke).

## [0.6.1] - 2026-12-24

- Shorten the Sinhala `Swap panes` shortcut label so the Keyboard Shortcuts sheet stays within its column width budget with newer Noto Sans Sinhala font metrics (`noto-fonts` 2026.12) (#869).
- Scan and sum every `[heap]` VMA in `/proc/self/maps` and `/proc/self/smaps` in `src/heap_tests.rs` so heap reclamation checks handle split `[heap]` mappings on glibc 2.43+ AArch64 systems with transparent huge pages (#869).
- Allow single-LSB (`+/- 1`) rounding tolerance in Quick Look JPEG full-source reuse checks while keeping strict length and bounded-frame separation assertions so package checks pass on x86_64 processors with AVX2 and FMA (#869).
- Synchronize the mock systemd socket thread and separate test probe budgets from the 50 ms production timeout in `app_scope` tests so loaded multi-core builds do not race probe authentication (#871).

## [0.6.0] - 2026-12-24

- Flea bundles its own AirDrop client and system radio service (`flea-airdrop` and `flea-airdropd`), discovers and reaches Apple peers on `brcmfmac` Wi-Fi cards (#799, #816, @netmojo), and reconciles the saved receive folder reliably across config updates (#740, #744, #801).
- Send and share files over Flux directly from the context menu and configure it in Settings > Plugins.
- Nine official cloud drive sidebar plugins (Box, Google Drive, iCloud Drive, MEGA, Nextcloud, OneDrive, pCloud, Proton Drive, and S3/B2, plus an opt-in Dropbox rclone example) and the Icons plugin ship bundled out of the box, with lifted row and transfer timeout limits and serialized plugin startup (#735, #738, #784).
- Configure file and folder icons in Settings > Plugins with curated presets and whole-filename or folder pattern matching, replacing the legacy Change Icon modal (#737; #749, #752, @CompilingThings).
- JPEG, PNG, and camera RAW files render thumbnails directly in Flea's sandboxed CPU workers with no external system thumbnailer required (#806).
- Native sandboxed CPU previews and thumbnails now cover ASCII and binary DXF drawings (#766, @muellan), 3D models and print files (STL, OBJ, 3MF, G-code, BGCode), WebP and QOI images (#402, #761, @k-kostin), plus OFF meshes, ZIP/KRA/ORA/CBZ/EPUB/ODF/OOXML containers, audio cover art, PSD/PSB, fonts, HDR, and TGA.
- View, search, and rebind shortcuts visually with the new interactive keyboard shortcut editor in the Keyboard Shortcuts sheet (`?`) (#435, @erikrjohansson).
- Bind custom `goto` shortcuts in `keys.toml` to jump straight to any folder (#726, @ecruzolivera), with unified custom keybind dispatch, punctuation handling, and atomic keymap saving (#750, @muellan).
- Reorder List view columns in Settings > View > Columns, with narrow-pane priority dropping so essential columns stay readable (#693, @kansoit; #779, #824, @filip-spaldon).
- Show and sort files by creation (birth) time with the new Created column in List view (#535, @mdKNEET; #786, @edmooredop).
- Toggle "Open folders in place" in Settings > View > Opening (on by default) to choose whether folders expand inline as an outline tree in List view (#777, #825, @filip-spaldon).
- Pasting files while focused inside an expanded folder lands them directly inside that folder (#449, #821, @muellan).
- Pasting a filesystem path in the main window or file picker opens its folder and selects the item (#382, @parker-brown-family; #509, #817, @Imacx-maria).
- Press `Shift+F3` in Dual view to swap the two panes' folders while keeping each pane's Back history and row screen line intact (#243, #823, #831, @muellan).
- Going Back, Up, or swapping panes keeps the cursor row at its previous vertical position on screen (#778, #822, @filip-spaldon).
- Press `Shift+Enter` to accept the current filter line (#475, #818, @group6digital).
- Extending a multi-file selection keeps the preview pane updated to the active cursor row (#461, #820, @vmarcinko).
- Opening a sidebar plugin row returns keyboard focus straight to the file list (#828, #830, @neuromante).
- Zoom Quick Look previews with trackpad pinch gestures or `Ctrl`+wheel and pan smoothly across zoomed images (#505, #511, @MDrueke).
- Transparent images in Quick Look get an adaptive edge-aware backdrop with keyboard matte cycling (#518, #723, @Motzemoere), and Quick Look videos paint at their exact decoded pixel dimensions (#809).
- The XDG file picker adds a New Folder button in directory and save modes (#431, @ciphercore), a Modified column and sort toggle (#460, @marcusorjames; #725, @meviusisback), shared Search and Filter behavior (#743, #745, @TallB3), and `goHome` plus keyboard navigation parity (#741, #746, @TallB3).
- Overlapped GUI startup and scoped redraws reduce launch and frame work (#800), local file copies use kernel transfers (#789), folder size walks run in parallel (#790), backend paths for lists, Git, Trash, and watches are faster (#794), Trash delete reviews read and write in blocks (#803, @Jordan-Hall), and the TUI draws its first frame without waiting (#808).
- Grid thumbnails decode at viewport size with farthest-first eviction and enough cache capacity to retain a full QHD scroll-back without re-decoding (#810, #833), and leaving Dual view retires the hidden right pane after 3 seconds.
- Empty folders draw a static 9-band spiral at 0 Hz with Omi animations off by default (toggled by a single Show Omi switch, #780), background timers and watch retries are gated at rest, and the media preview helper blocks event-driven without 10 ms polling (#832).
- Listing, view, and preview transitions stay atomic with no intermediate blank frames (#788), and the first drag of a session warms cleanly without a cold raster stall (#829).
- Standardized spacing, radii, 2px left focus accents, segmented controls, and icon cohesion across all surfaces, bundled JetBrains Mono NL fallback fonts (#787), neutral spiral logo with theme-matched Omarchy dock icons (`flea --icons`), a blue fallback accent when no system theme is present (#783), and compact round file tag dots below captions (#819).
- The header sidebar toggle stays reachable when the sidebar is hidden (#524, @kevinbsr), Settings > Menus is simplified into grouped switches while Settings > View adds `scrollKeepsCursor` (#579, @filip-spaldon) and drops the redundant Row density default hint (#781), action labels drop trailing ellipses (#762), and dialogs, Settings search, tag swatches, and picker filters keep single-owner keyboard focus and consistent contrast (#776, #795).
- Focused inputs and selections are exposed to AT-SPI screen readers (#798, @jondkinney), detached app launches run in scoped systemd user scopes (#775, #782, @ahmedsrea), and Khmer Unicode filenames wrap cleanly in Grid with tall line spacing (#805, #815, @qwlp).
- Same-mount moves use native renames on `fuse.megafs` (#768, @nimatrueway) and try server-side directory renames first on `fuse.rclone` (#747, #751, @rrryazand).
- Opening an archive extracts it directly with smart single-folder unwrapping and collision-safe naming (toggled in Settings > View > Opening, on by default; #853, #857, @GruperTal), and archive extraction invokes the resolved `bsdtar` path inside the sandbox for NixOS and non-FHS setups (#840, #841, @dirkvdb).
- Browse Tailscale Tailnet machines directly in the sidebar (#836), including hosts that share over SMB alone (#845, @Jordan-Hall), while filtering out installed snap squashfs mounts (#844, @Jordan-Hall).
- Faster cold startup with single-commit Wayland first-frame pacing, cold readahead, ICD exclusion cache, unused Lavapipe skipping (#847, @Jordan-Hall; #862), and rested folder-size walks between watched re-lists (#860, #861, @Jordan-Hall). Median first window is 182 ms on 100,000 files in the published batch (196 ms pooled over three batches), with 376 ms settled and 40.1 MiB PSS; 149 ms and 39.4 MiB PSS on 2,000 media files; and search over 1,000,000 files gives a first result in 41.9 ms and a full index in 312 ms ([data and ranges](https://github.com/thisisgm/flea/blob/v0.6.0/docs/bench/0.6.0-20261224.md), #864).
- End-to-end hardening across transition atomicity (#859), Grid and Glassy contrast and preview sharpness (#855, #858), keyboard repeat guards and focus (#848), sandboxed PDF/Markdown/HTML previews and durable cross-device moves (#850), GPU fallback and AirDrop updater packaging (#851), TUI raw-path/16-color/panic safety (#849), bounded remote/plugin/transfer timeouts (#852), RTL/AccessKit/locale parity (#854), and scoped app Vulkan environment cleanup (#865).
- Added `packaging/flea.usage.kdl` CLI spec, `packaging/flea.1` manpage, packslip release attestation (#732), `tak.toml` CLI instruction benchmarks (#733), `mise.toml`/`mise.lock` pinned developer tooling, and hardened CI and test reliability.

Thanks to @ahmedsrea, @ciphercore, @CompilingThings, @dirkvdb, @ecruzolivera, @edmooredop, @erikrjohansson, @filip-spaldon, @group6digital, @GruperTal, @Imacx-maria, @jondkinney, @Jordan-Hall, @k-kostin, @kansoit, @kevinbsr, @marcusorjames, @mdKNEET, @MDrueke, @meviusisback, @Motzemoere, @muellan, @netmojo, @neuromante, @nimatrueway, @parker-brown-family, @qwlp, @rrryazand, @TallB3, and @vmarcinko.

## [0.5.2] - 2026-12-18

- Folders and files support custom icons via GIO `metadata::custom-icon`, `.directory` entries, and zero-code icon packs (#530, @ArthurWillers).
- Quick Look previews glTF 2.0 and GLB 3D models (#696, @electricganesha).
- Added a Google Drive sidebar place plugin and SVG marks for the Syncthing and Torrent plugins.
- Sidebar favorites can be renamed inline from their context menu (#448, @vmarcinko).
- Right-to-left (RTL) and bidirectional filenames keep extensions and trailing year or version tokens in visual order across List, Columns, Grid, hover tips, tabs, Properties, and Trash (#719, @ahmedsrea).
- Standard cut, copy, and paste work across dialogs and text inputs, including Connect to Server and archive password modals (masked password fields allow pasting while blocking copy and cut).
- Non-FHS and multi-distro Linux parity: standalone Language subpage in Settings > About on non-Omarchy desktops, Hyprland-only Display options hidden outside Hyprland, distro-neutral copy, and the `~/.gvfs` bridge hidden from Network (#701, @dirkvdb).
- Opening a single image passes only that image to the default application (#706, @dirkvdb), TIFF decode memory budgets and TUI EXIF orientation apply consistently, and hidden filter rows, Search, Portal, IME composition, and Glassy Search/Trash chrome stay unified across views.
- Trimmed media session memory, packed backend startup layout, updated the Nix flake to fetch nixpkgs from the `nixos-unstable` tarball (@SimplyMao), added automated `update-feed/stable.json` and nightly release feed publishing, and upgraded the codebase to Rust 1.100.1 and Edition 2024.

Thanks to @ahmedsrea, @ArthurWillers, @dirkvdb, @electricganesha, @SimplyMao, and @vmarcinko.

## [0.5.1] - 2026-12-16

- Flea installs and runs on NixOS through its Nix flake, with package, overlay and Home Manager outputs, working previews and thumbnails on Nix store layouts, and a NixOS guard in `packaging/install.sh`.
- Plugins can provide custom file icons by MIME type in List, Grid and Columns, while keeping Flea's built-in icons unchanged unless a plugin is enabled (#687, @qwlp).
- Browsing folders with videos or RAW photos no longer logs false `Quick Look could not draw: the decode failed` errors to the terminal (#690, @ahmedsrea).

Thanks to @ahmedsrea and @qwlp.

## [0.5.0] - 2026-12-15

- Flea runs on any Linux distribution without Omarchy, with standalone relocatable releases, `packaging/install.sh`, and stable and nightly update channels on `x86_64` and `aarch64`.
- GUI and TUI themes follow Omarchy, custom `~/.config/flea/colors.toml`, KDE, GTK and XDG desktop portal colors, with standalone GTK, locale and icon fallbacks when Omarchy is not installed.
- Packages ship AppStream metadata and make `omarchy` an optional dependency (#492, @sette7blo).
- File and text clipboard copies work on X11 as well as Wayland.
- Whole-app idle memory drops by 55% in Grid and 42% in List (250-image folder), idle wakeups drop by 97% with zero idle CPU, Grid scrolling uses 5x less total CPU including sandboxed workers, and floating live resize runs 25% faster with no blank or flicker frames.
- Search returns results sooner on large folders, searches file contents over 2x faster across multiple threads, uses less memory and ranks literal filenames higher, while skipping pseudo and idle automounts (#510, @Alpakinator).
- A search result's path can be copied while typing the query (#473, @NicolasDorier).
- List and Grid views offer an optional resizable preview pane that shares one saved width and toggles from the toolbar.
- Document previews support text selection and copy, and address-bar word selection stays on valid UTF-8 boundaries.
- Text, code, Compare and Markdown previews scroll by line height with the wheel and no longer flicker their loading icon (#488, @atomicol; #525, @peracchi).
- Browsing continues beside a running Jobs card (#398, @MISTERNEGATIVE21; #496, @lbssousa; #501, @kill74).
- Copy, cut, carry and copy-path hotkeys act only on filter-visible selected rows in a filtered listing (#678, @muellan).
- List scroll position stays steady at scrolloff edges (#489, @atomicol).
- Clicking an unmarked row selects it on press (#506, @MDrueke), per-folder `.hidden` files hide matching names (#491, @ahmedsrea), hidden filenames are shaded (#500, @filip-spaldon) and the Trash Name header aligns above row icons (#586, @filip-spaldon).
- Context and popup menus follow pointer hover consistently regardless of Highlight on hover, and Columns folder clicks, dividers and empty-state notices stay steady without layout jumps.
- Size-sorted order and selection stay steady, Quick Look stepping stays atomic, scroll restores after a keypress and the file picker has higher contrast.
- Translucent glass has higher icon and chevron contrast, follows the Omarchy 4.6 Glassy opacity rule, paints marked rows with the theme selection fill and exposes viewport controls to screen readers.
- Settings search accepts typing immediately after `/` or clear, adds a clickable search button in the Settings header, and applies Settings and plugin controls live.
- `keys.toml` supports `replaces` and `action = "none"` to override or unbind built-in chords, and the TUI adds a Yazi key preset (#426, @muellan; #430, @Akuyumu).
- File picker parent path segments are clickable (#354, @dyedfox; #446, @manish0467; #485, @lucaskup), Ctrl+L works from the save dialog filename field (#503, @NicolasDorier) and double-clicking confirms a multi-file picker selection (#570, @MDrueke).
- Plugins can draw send-target marks in file menus (#441, @JaxonWright), scope menu actions to folders (#383, @neuromante) and receive settings updates while idle (#493, @JaxonWright).
- The window IPC socket multiplexes persistent JSON-RPC sessions with read-only snapshot and wait calls, and `flea --mcp` serves read-only MCP CLI tools.
- Opening a new window or file picker keeps an idle discrete GPU suspended on hybrid laptops (#664, @wmertens).
- Oversized compressed BigTIFF files are refused cleanly instead of aborting the thumbnail worker (#656, @atsyplenkov).
- Right-to-left filename tips in Grid wrap without crashing (#640, @realazizk) and Grid filename tips stay inside the window (#665, @Synergy1610).
- Non-image files with a generic image icon open normally (#495, @adameq), image conversion applies EXIF orientation before stripping metadata, and `flea --default` replaces Folio cleanly on Omarchy 4.6 (#429, @rez1-dev).
- LocalSend discovers and sends without a terminal and supports LocalSend 1.19 (#504, @ujo4eva; #516, @aduv0000; #521, @dreevelle).
- AirDrop binds sends to the peer MAC address, listens on port 8770 and restores Wi-Fi after receiving (#459, @Pixel-Minions).
- Refused NTFS mounts retry read-only, FileVault volumes are refused cleanly, and the unlock card's password toggle and Backspace work reliably (#483, #494, @JonathanPitre).
- Regular files upload cleanly to MTP devices (#537, @jvlianodorneles), row info skips triggering automounts (#486, @hachre), filesystem root mounts are preferred over bind mounts (#515, @JonathanPitre; #526, @mecamangeg), Network stays visible in the sidebar when no shares are saved (#529, @zorzysty) and Git status refreshes when a repository changes (#487, @muellan; #499, @kill74).

Thanks to @adameq, @aduv0000, @ahmedsrea, @Akuyumu, @Alpakinator, @atomicol, @atsyplenkov, @dreevelle, @dyedfox, @filip-spaldon, @hachre, @JaxonWright, @JonathanPitre, @jvlianodorneles, @kill74, @lbssousa, @lucaskup, @manish0467, @MDrueke, @mecamangeg, @MISTERNEGATIVE21, @muellan, @neuromante, @NicolasDorier, @peracchi, @Pixel-Minions, @realazizk, @rez1-dev, @sette7blo, @Synergy1610, @ujo4eva, @wmertens and @zorzysty.

## [0.4.3] - 2026-11-14

- A touchscreen works again on Wayland: a tap clicks, a double tap opens, and a moving finger scrolls List, Grid and the preview (#479, @nicolasfalesy).
- A window left open and idle no longer climbs in CPU and memory (#478, @Imacx-maria).
- A window whose graphics device was lost, by a driver reset or a GPU fault, draws again on its own instead of staying blank until it is closed (#478, @Imacx-maria).
- The first file or folder drag of a session shows its drag image at once instead of freezing the window (#463, @nicolasfalesy).
- A folder under a drag no longer says "copy here" for a moment before "move here".
- Thumbnails no longer go missing in Grid under a filter or a search, and a switch from a filtered Grid to List or Columns lands with the cursor row fully in view (#477, @muellan).
- After a delete the cursor stays on the place of the first deleted file in List, Grid and Columns, instead of following a row far away in a long folder (#476, @muellan).
- After a drop, a paste or a move the listing keeps its scroll position and cursor instead of jumping to the top.
- Folder sizes stay on screen while a folder is read again after a move, a paste or a change inside it, instead of blinking to the pending dot.
- In Settings > Keys the Keyboard Shortcuts hint no longer draws over the key rows at a fractional display scale (#482, @atomicol).
- A BitLocker partition shows as a locked drive and opens the unlock card, as a LUKS one does (#480, #481, @JonathanPitre).
- HDR video previews (HLG and PQ) keep their highlights instead of drawing overexposed (#474, @sixers).
- A 3MF project with many parts previews instead of ending the preview worker (#467, @ids444).
- Delete Permanently works on rclone mounts that renumber a file when it is renamed, for files and folders, and a refused delete no longer renames every object on the mount (#464, @lzm3, @jekitf).
- Folder sizes no longer cross into, or mount, autofs and network mounts below the folder being measured (#458, @hachre).
- A favorite whose folder comes back opens again without restarting Flea (#462, @nicolasfalesy).
- A phone folder that stops answering shows Reload in its not-responding state (#144, @mfilm77).
- A file dropped on a symlink that points at a folder lands in that folder, as on a folder row.
- Settings > View offers Wrap at row ends, off by default: in Grid, Right on a row's last tile moves to the next row's first and Left on a row's first tile to the previous row's last (#434, #433, @letargopausado-byte; #447, @manish0467; #439, @reverb256).
- Shift+Left and Shift+Right extend the selection in Grid. Both are new default keys in the listing, so a custom binding of either key no longer acts in List and Columns; the terminal interface and the sidebar are unchanged.
- With a filter on, Home, End, Page Up, Page Down, Left and Right follow the files being shown, whether Wrap at row ends is on or off.
- Under a filter that shows close matches, Shift with the arrows, Select All, and reveal after a click or a rename follow the order on screen.
- A filename too long for its row or tile shows whole in a tip while the pointer rests on it, in List, Columns and Grid (#352, @dyedfox; #214, @AksharP5).
- Ctrl+Left and Ctrl+Right move by word, Ctrl+Home and Ctrl+End reach the ends, and Shift extends the selection, in the address bar, Search, Filter, the rename field and the file chooser's name field (#466, @jotapesse).
- The file chooser goes Back and Forward with the mouse side buttons (#455, @chrizbee).
- The file chooser shows an application's own button label without its mnemonic underscore (#457, @derekroper).
- Folder size answers that repeat the size already shown no longer redraw their rows, and a small scroll keeps the size walks of rows still on screen (#400, @iccodes, @Loafer19).
- Leaving a folder stops a video thumbnail that is still decoding (#403, @k-kostin).
- Restore All in Trash finishes sooner on large selections, with the same recovery guarantees.
- A rename refused on the last visible row scrolls its message into view, in List, Columns and Grid.
- A click that ends a rename selects the row under the pointer even when the rename lands first.
- A click in Grid no longer pulls the cursor back to where List was scrolled.
- Print, Convert and Combine handle a path that holds a percent sign on ImageMagick 7.1.1.
- About > Updates names the package manager on every packaged install, and a keyboard rename that is refused says so in the rename sentence.
- The source builds on Rust 1.99 and later and is clean under Clippy on Rust 1.100.0. A source build through rustup selects Rust 1.100.0 from `rust-toolchain.toml`; a distribution cargo keeps its own compiler.
- The GUI library tests pass under default test parallelism, and the tools run on Python 3.15 (#456, #413, @reeseroyster).

Thanks to @AksharP5, @atomicol, @chrizbee, @derekroper, @dyedfox, @hachre, @iccodes, @ids444, @Imacx-maria, @jekitf, @JonathanPitre, @jotapesse, @k-kostin, @letargopausado-byte, @Loafer19, @lzm3, @manish0467, @mfilm77, @muellan, @nicolasfalesy, @reeseroyster, @reverb256 and @sixers.

## [0.4.2] - 2026-11-11

- A new search starts in the current folder (#451, @muellan).
- Large folders open at Tight row density instead of failing to load (#454, @austrasien).
- A second file paste queues behind a running transfer, with each job keeping its own progress, Cancel, receipt and Undo (#443, #444, @AksharP5).
- Copy, move, rename, Trash and delete act on the selected file when its name is not valid UTF-8, even beside a file with the same displayed name.
- A cross-drive move keeps its source intact if the new copy cannot be verified or a read-only parent prevents removal.
- Copies to removable drives confirm the written data before reporting completion, including encrypted USB drives, SD cards and Thunderbolt storage.
- Trash works on btrfs subvolume and bind mounts that GIO refuses, with listing, restore and Empty Trash supported (#436, @AkitaOnRails).
- Empty Trash from the sidebar keeps the current folder behind the confirmation card (#419, @k-kostin).
- Extract is available for several selected archives, with a separate job for each (#397, @MISTERNEGATIVE21).
- Extract, Compress, Convert and Combine publish complete outputs on rclone and WebDAV mounts without reporting a successful copy as failed (#370, @vitonique).
- Files with no known extension preview as text or code when their contents identify them, including executable scripts with a shebang (#377, @mtp13; #393, @filip-spaldon).
- A click on a playing video pauses it, and another click resumes it, in Quick Look and the preview pane (#424, @timothy-ecc).
- Videos with rotation metadata play in the right orientation without crashing the media helper on libmpv 0.41 (#450, @kevinpardo).
- A copy button beside the address bar copies the folder path, and a single click on empty address space opens the path editor (#327, @dpan).
- F3 toggles Dual and returns to the previous view, and Dual is remembered across relaunch.
- A folder open in both Dual panes keeps the same remembered sort in both (#179, @zm14).
- Settings > View offers Show tabs as icons, off by default (#308, @jlahijani).
- Settings > View can hide Omi in empty folders or stop the empty-folder messages rotating.
- Highlight on hover also controls sidebar, breadcrumb and share-row highlights, and stays off by default (#230, @alextakitani).
- Tag colors stay distinct from one another in listings and menus on the bundled themes.
- Columns thumbnails appear on every visible row at the chosen Row density.
- Dragging a selection band over a filtered listing marks only the files being shown.
- Up and Down in a filtered Grid move by the rows being drawn.
- Search keeps marked files, the cursor and the scroll position when files in its scope change.
- Search results still load when row density, text size or window height changes while the search is running.
- Filter and Sort stay disabled while Search is open, including while its query is being typed.
- One Enter in Search, Find or Filter opens the highlighted file or enters the highlighted folder.
- Fuzzy search highlights only the letters that matched, and long no-match headlines fit inside the pane.
- A double-click also selects a word in the card, Settings and Save-name fields.
- The address, rename, search, filter, Settings and Save-name fields offer a right-click menu with Undo, Cut, Copy, Paste and Select All.
- Dragging in the Save chooser name field selects text.
- Inline rename keeps the typed name and refuses the change if another file has replaced the selected one, whether rename started from the keyboard or the menu.
- Escape keeps an inline rename open while its change is pending, and renaming to a hidden name says why the row disappears.
- Carried files land in List, Columns, Grid and another Flea window; Escape in either window cancels the carry.
- The footer's Undo hint works on click, and completed undo and redo refresh the folder even when no file-watch event arrives.
- Undo and redo work inside the Trash view and show their receipts there.
- Restore recreates a missing original folder, and damaged Trash records no longer hide healthy entries.
- Empty Trash also removes leftover files and records omitted from the listing, and reports entries it cannot remove.
- Large Trash selections undo and restore faster.
- Tab and Shift+Tab reach Empty Trash, and the Trash view updates from the first real change after it opens.
- A single Permissions change and a Convert output can be undone, and Convert uses a free copy name when its output name is taken.
- Compress and Extract choose a free copy name when the destination name is taken.
- Archives keep names beginning with @ or a dash literally; ZIP skips pipes and devices and explains names it cannot preserve.
- Paste and Extract catch names that collide on a case-insensitive drive, and undo and redo preserve the original spelling, including on exFAT.
- Copy, folder-size walks and delete handle deeply nested folders without a stack overflow or running out of open files.
- Sparse files keep their holes when copied where the filesystem supports it, and Duplicate and Keep both work with names near the filename-length limit.
- A copy reports failure if its source is truncated before it finishes.
- Copies that exceed a shell file-size limit report an error without interrupting the rest of Flea.
- Convert and Combine keep percent signs in output paths literal.
- Eject and unmount refuse while a transfer uses the drive, name the running job, and keep the folder and transfer card in place.
- An open folder that disappears returns to its nearest surviving parent.
- Revisiting a folder recomputes its size when files have hard links outside it or the filesystem cannot report remote changes.
- Text and Markdown previews read UTF-16 and Windows-1252 text and omit the byte-order mark.
- CSV columns widen for longer values found while scrolling, and a spreadsheet's reading mark clears when the new sheet appears.
- Font previews use characters the font contains.
- Quick Look moves one file at a time over Grid, and opening it stops media in the Columns preview beneath it.
- End and Ctrl+End reach the final page of a code preview.
- Properties shows photo Camera, Lens, Exposure and Taken details.
- Empty files open in the application for their filename type.
- Permissions explains a read-only mode, keeps invalid Octal text for correction, retains the form after a failed change, and scrolls in a small window.
- Space toggles Always in Open With, and a failed launch keeps its reason visible.
- AirDrop shares one Receiving state across windows, stays responsive during changes, and shuts down cleanly on quit.
- AirDrop reports received files, links and failures in the footer and names the receiving device on send jobs.
- Shelf offers Copy to Clipboard for files (#361, @Ewerton).
- Plugin sidebar places keep their section titles and can draw the plugin's own mark (#418, @rms1982).
- Installed plugin executables start without an intermittent Text file busy refusal.
- Plugin menu actions reach the selected provider, and a refused destination keeps its reason.
- Settings opens at a wider size, long labels and hints fit, and keyboard-shortcut columns keep their chords whole.
- Job headings, plain-text file kinds and file-operation refusals read in the selected language, and right-to-left hints keep Latin key chords in order.
- Filenames in rows and breadcrumbs omit bidirectional override characters from their displayed text.
- A held settings lock opens a read-only session instead of hanging startup, and invalid saved settings start on defaults while preserving the original file.
- Settings and Favorites keep read and navigation errors visible instead of silently discarding them.
- Scrolling Favorites retries a stalled status check.
- Footer errors clear on their own, a new notice replaces an old error, and Retry appears only when another attempt can help.
- Failed-job reasons wrap inside the card, and network folders use their saved sidebar label without showing unknown free space as zero.
- Returning focus to Trash keeps keys on Trash, hidden controls leave the Tab order, and Tab and Shift+Tab move a menu's highlight.
- Tab-number and tab-move keys work from the sidebar, and a right-clicked Columns row keeps a visible menu target.
- Menus can open beside a running Jobs card, and Trash is refused before deletion is armed on a phone or mount without Trash.
- Ctrl+P reaches Print and appears in the menu's key hint.
- About identifies a flea-bin installation as a Release build.
- The TUI honors NO_COLOR, keeps menu and card focus visible, and draws readable image and 3D previews in monochrome and 16-color terminals.
- The TUI opens symlinked folders under the link's path and explains a broken link.
- TUI Find and Filter open the highlighted result with one Enter, and Right or l chooses a file in chooser mode.
- Ctrl+click in the TUI keeps the previously clicked row in the selection, and F5 reloads.
- The TUI preview, key sheet and Properties answer paging and first/last keys, and p plays or pauses TUI media.
- TUI Go to folder cleans up dots and trailing slashes without resolving links, and r copies a relative path.
- TUI editing and bulk rename use VISUAL before EDITOR and name a missing editor or helper program.
- TUI receipts remain visible during Find, modified Return and Space do not accidentally accept fields or toggle options, and the key sheet fits a short terminal.
- flea --help, -h and -V answer directly, and unknown options are refused.
- Arch packages declare their conflict with mutt so pacman explains the shared /usr/bin/flea path (#437, @synacktic).
- The command interface distinguishes a closed window from a window that dropped a request without replying.

Thanks to @AkitaOnRails, @AksharP5, @alextakitani, @austrasien, @dpan, @Ewerton, @filip-spaldon, @jlahijani, @k-kostin, @kevinpardo, @MISTERNEGATIVE21, @mtp13, @muellan, @rms1982, @synacktic, @timothy-ecc, @vitonique and @zm14.

## [0.4.1] - 2026-11-08

- The AirDrop plugin, off by default, sends files to nearby Apple devices and accepts incoming files from a notification; it is built on [owly](https://github.com/t4t5/owly/releases/tag/v0.4.0) by @t4t5 and needs a supported Wi-Fi card and the owly package (#369, @netmojo).
- The file menu shows Properties and Permissions, Show Hidden Files and Hide Code Icons move to the background menu, a customized menu list is kept, and Settings > Menus brings either row back.
- Relative Path in the Copy As flyout copies paths relative to the listed folder (#296, @root1945).
- Network's + lists nearby hosts when Settings > Places > List nearby hosts when adding a share is on, off by default (#343, @gdeyoung; #32, @nixfred).
- Dragging while renaming selects filename text, and a double-click selects a word in every text field (#396, @k-kostin).
- The > and < keys open or close every marked folder in place, and a folder toggles from its mark without moving the cursor or a flicker (#412, @muellan).
- The Save chooser names a new folder before it is made (#417, @MrVoicer; #304, @OldJobobo).
- Save is enabled for the caller's file name when the Save chooser starts in an empty folder (#428, @vitonique).
- The first window opens faster (#381, @chrispository).
- 4K HDR video previews play at full frame rate.
- An idle NVIDIA GPU on a hybrid laptop stays suspended while it drives no display, unless FLEA_VK_KEEP_NVIDIA=1 is set (#376, @neuromante).
- Trash rows stay drawn while scrolling, on a refresh and when Trash changes (#422, #423, @Loafer19).
- Columns rows draw at the chosen Row density (#388, @brianblakely).
- TUI folder sizes survive tab switches, and a folder is walked again only after it changes (#390, @brianblakely).
- Tab and clicks stay off an empty TUI preview, so q still quits (#389, @brianblakely).
- Git marks show on rows inside folders opened in place (#411, @muellan).
- Highlight today's dates takes effect and refreshes at midnight (#427, @muellan; #408, @filip-spaldon).
- The Flash image row is reachable from the keyboard when Flash opens from a drive, and the image chooser says why it failed (#416, #415, @simonhull).
- Updating under a Lua-configured Hyprland session closes 0.3.12 windows (#414, @simonhull).
- One Enter in the Find and Filter lines acts on the highlighted row.
- A copied file or folder takes its final name only once it is whole, so quitting mid-copy leaves no partial file.
- LocalSend finds peers, sends and cancels reliably, including large sends and many files.
- Office document previews finish, large spreadsheets included, by converting the first 30 pages for the preview.
- The extraction card keeps the item count and bytes in step and shows a time left only when it can be estimated.
- A Cancel click closes the Compress and Extract password cards and the Settings > Plugins Add and Remove cards.
- The Compress format chips, the Encrypt checkbox and the Compress and Extract fields answer clicks.
- Quick Look decodes large PNGs faster and keeps the shown item until the next one is ready instead of fading.
- A file drag survives a workspace switch in List, Columns and Grid.
- Switching back to a tab keeps its remembered sort direction.
- Inactive windows draw a gray list cursor.
- Each tag keeps its own hue on every theme, so red, orange and yellow tags no longer draw green on Hackerman.
- A live language switch translates sidebar place names, the Projects row included.
- When no graphics driver can open a window, Flea names vulkan-swrast in the user's language and lists each refused adapter on stderr.
- The copy card's spinner is back, held still and dimmed while a job waits.
- The sign-in fields open when an SMB share lists nothing without credentials.
- The Grid cursor lands in the same place every time a filter clears.
- A small Copy As menu shows the half-row cue, and the HTML Source header has its word spacing back.
- The key sheet and the TUI use one Russian word for Select.
- The field benchmark reads NVIDIA GPU memory from the driver (#380, @nchudleigh).

Thanks to @brianblakely, @chrispository, @filip-spaldon, @gdeyoung, @k-kostin, @Loafer19, @MrVoicer, @muellan, @nchudleigh, @netmojo, @neuromante, @nixfred, @OldJobobo, @root1945, @simonhull, @t4t5 and @vitonique.

## [0.4.0] - 2026-11-03

- Flea's window is drawn by a new GPU renderer built on GPUI, with every view, card, menu, preview and dialog of 0.3.12 carried over. Machines without a working Vulkan driver fall back to software Vulkan and then OpenGL, and when no renderer can open a window Flea says so and points to flea --tui.
- Flea follows the system language and includes the 50 languages Omarchy offers, with missing strings falling back to English (#43, @eachann1024).
- On non-Latin keyboard layouts, digits and letter keys reach their bindings by their position on a US keyboard, while Latin layouts keep the printed key and typed text is unchanged.
- Theme, font and Window Transparency changes reach an open window at once, and window and card corners follow Hyprland's rounding.
- Ctrl+G searches the contents of files in the open folder (#252, @passport0819).
- Name search tolerates typos without listing a near match beside a real hit.
- Folders expand in place in List view (#113, @muellan).
- A tab can be dragged into its own window or onto another window, and files drag between panes and windows.
- A tab change closes the filter, search and Quick Look, and the tab strip exposes its controls to accessibility tools.
- With Start in set to Last folder, Flea restores tab folders and their order (#353, @dyedfox).
- X carries selected files to another application without moving the pointer (#57, @jesedv).
- Open agent here starts Omarchy's agent in the folder being shown (#61, @jesedv).
- Dragging the window's top bar moves the window, and a user@host:/path location opens as a network share (#32, @nixfred).
- Text in Markdown, Source and code previews can be selected and copied (#332, @axelfontaine; #358, @avillagran).
- Clicks used to select text in a JSON preview no longer pass through to the listing (#331, @axelfontaine).
- Image previews replace the cached thumbnail with an original decoded for the preview frame (#371, @letsfkccp).
- Quick Look images use the display scale when they are decoded (#336, @gjouret).
- PDF previews reopen without the image-reader crash reported on 0.3.12 (#347, @FortyTwoFifty).
- Moving to another video in Quick Look starts a fresh player that plays at once (#364, @jessekalil; #365, @aholbreich).
- 3D models and toolpaths, including STL, OBJ, PLY, 3MF, STEP and G-code, preview in the preview column and Quick Look.
- Markdown tables size their columns to their contents.
- Properties on several items shows their combined size, kinds and counts (#316, @muellan).
- The filter matches every name in a large folder, and clearing a deep filter restores the listing (#315, @muellan; #318, @itsmunzir; #362, @hegjon).
- List rows update their hover after a re-read, and each pane keeps its own row details.
- Folder sizes and size sorting no longer walk into a network or rclone mount (#368, @group6digital).
- Properties waits for a folder's full size and says unknown when none could be read (#172, @nerdislb).
- Emptying a large Trash starts as a cancelable job while the window stays responsive (#321, @muellan).
- Delete on a location without Trash offers permanent deletion (#325, @tko76).
- Copy and move jobs queue while another transfer is running (#363, @jakovius).
- Send with rclone uploads a file or folder as a checked job with progress and cancellation (#176, @nerdislb).
- The extract card shows progress while 7z unpacks (#264, @MISTERNEGATIVE21).
- Extracting onto an rclone mount falls back to a checked copy when no-replace rename is unsupported (#370, @vitonique).
- Navigation stays responsive after a rename (#265, @mubshrx).
- Enter and Open open every selected file with its default application (#288, @murilocb; #350, @OldJobobo).
- Opening a program on a noexec volume or without its run bit says why it could not run (#330, @jesusalcaladev).
- Open in terminal uses the selected row's folder and opens Ghostty in a fresh instance (#373, @chrispository).
- F and B page text, Markdown, PDF and office documents in Quick Look and the preview column (#320, @muellan).
- Bulk rename buttons take a click and Edit in Terminal is reachable from the keyboard (#305, @muellan).
- Unlock and bulk rename cards grow with the text size (#310, @OldJobobo).
- Copy and cut marks line up in List, Columns and Grid (#242, @muellan).
- The Kind header and cells stay on the right while their divider is dragged (#348 and #349, @felixzsh).
- A narrow List pane drops optional columns in order, and hidden columns reserve no width (#333, @razmikb; #366, @aholbreich).
- F4 fits enabled columns even when the window is too narrow to draw them (#375, @aholbreich).
- A resting pointer does not leave a hover highlight while the keyboard drives the listing (#322, @AyushKr2003).
- A FUSE folder is read again when the window returns to it (#324, @gjouret).
- CSV and TSV previews keep quoted headers aligned after a UTF-8 byte-order mark (#355 and #356, @AksharP5).
- A match late in a long name no longer paints over the next column (#326, @joebaus).
- The text size keys work with Ctrl alone as well as Ctrl+Shift (#302, @root1945).
- An .otf font that the system types as an office file previews as a font (#314, @avillagran).
- The file picker rail lists the same places as the main rail (#205, @akitaonrails).
- The file picker filters names in Browse and Recent (#297, @NjengaFelix; #312, @pvpmartins; #319, @itsmunzir).
- A Save dialog can create and enter a folder without leaving the dialog (#304, @OldJobobo).
- Clicking an existing file in a Save dialog fills Filename and selects its stem (#337, @vitonique; #367, @aholbreich).
- The file picker accepts path presses and Ctrl+wheel Grid zoom and keeps the requested hidden-file setting (#338, @OldJobobo).
- The file picker follows the Single Click setting (#372, @jotapesse).
- A long menu label ends in an ellipsis inside its row (#214, @AksharP5).
- An internal NTFS volume stays listed with Show unmounted drives off, and an idle HFS+ drive unmounts cleanly (#232, @MiguelDebruyne).
- The network rail collapses automatic CIFS child mounts of the same share (#374, @EmilsValdmanis).
- Thumbnailer field codes expand inside options such as --output=%o (#339, @k-kostin).
- F3D thumbnailers receive expanded options and a bounded 3 GiB address-space allowance (#357, @not-that-nda).
- Previews release images when selection changes, and a crashed window is not relaunched in a loop (#151, @marvreichmann).
- Third-party plugins run as separate processes, with settings, menu actions, key bindings and previews drawn by Flea.
- Plugin startup failures identify the plugin that failed, and PLUGINS.md provides the protocol and working examples.
- Flea checks for and installs updates through the Omarchy Package Repository.
- Convert processes selected images as a batch (#269, @muellan).
- The terminal interface previews office documents and 3D models, searches names and contents, and gains Print and Convert cards.
- The terminal interface can clear its selection without clearing the filter (#164, @muellan; #317, @itsmunzir).
- Architecture documentation is split into indexed files so AGENTS.md fits within 32 KiB (#299, @wmfeht).
- The architecture notes describe the terminal interface that now ships (#198, @johnkattenhorn).
- The fetch_update warning is suppressed without requiring a newer Rust API (#334 and #335, @paulnunezm).
- Test and benchmark drivers report missing optional tools before starting (#344 and #345, @gdeyoung).

Thanks to @aholbreich, @akitaonrails, @AksharP5, @avillagran, @axelfontaine, @AyushKr2003, @chrispository, @dyedfox, @eachann1024, @EmilsValdmanis, @felixzsh, @FortyTwoFifty, @gdeyoung, @gjouret, @group6digital, @hegjon, @itsmunzir, @jakovius, @jesedv, @jessekalil, @jesusalcaladev, @joebaus, @johnkattenhorn, @jotapesse, @k-kostin, @letsfkccp, @marvreichmann, @MiguelDebruyne, @MISTERNEGATIVE21, @mubshrx, @muellan, @murilocb, @nerdislb, @nixfred, @NjengaFelix, @not-that-nda, @OldJobobo, @passport0819, @paulnunezm, @pvpmartins, @razmikb, @root1945, @tko76, @vitonique and @wmfeht.

## [0.3.12] - 2026-10-16

- Stock Transparent draws Flea the way Omarchy draws its own file browser, instead of stacking a second transparency on it (#323, @joebaus).
- A Window Transparency switch changes an open Flea window without a restart (#323, @joebaus).

Thanks to @joebaus.

## [0.3.11] - 2026-10-15

- Markdown and HTML render in Quick Look and the preview column (`r` toggles Source), with scripts and remote content blocked in HTML previews (#204, @fsrodrig).
- Tall previews fill the column above one facts line, and `i` switches to the full facts table (#208, @iccodes).
- CSV and TSV files preview as paged tables, camera RAW files preview from their embedded JPEG, and Quick Look adds font samples and side-by-side file compare (`y` copies unified patch); `F`/`B` page text and Markdown previews, and PDFs scroll as a continuous page stack in the preview column.
- Language icons are enabled by default in List, Grid, Columns, and Quick Look; code previews use theme colors, JSON previews pretty-print, GIFs animate while visible, and AppImages show their own icons.
- Media keys control preview playback, video playback keeps the screen awake, and the preview column edge is resizable.
- Dragging a file onto Trash in the sidebar trashes it with Undo (#235, @t1nk333r); files can also be dropped onto favorites and mounted drives in the sidebar with Undo.
- Mounted ISO images appear in the sidebar and detach their loop device on eject (#196, @MISTERNEGATIVE21; #234, @martythedev-tech).
- Save dialogs focus the filename field (#191, @dyedfox), the file picker inherits the saved hidden-file setting (#313, @choirib), and Downloads/Pictures/Videos default to newest first.
- Glassy mode gives file lists their own background opacity while keeping glass on the sidebar and window chrome.
- Thumbnail queue waits cleanly when all workers are busy (#268, @mrphonk), Grid tiles redraw after window shrink (#294, @dyedfox), PIE executables offer Run (#301, @Heus-Sueh), Cancel stops stalled FUSE copies (#144, @mfilm77; #247, @itsmunzir), and drive power-off checks mounted sibling volumes (#232, @MiguelDebruyne).

### Known issues

- Local-list startup uses 0.82-0.91 s of CPU, compared with 0.77-0.80 s in 0.3.10.
- Long sessions can retain render resources (#151, @marvreichmann).
- Office document previews can fail inside the sandbox; first previews from network shares, large-copy progress, and Dual scrolling need further latency work; and physical-phone and HFS+ fixes need hardware verification (#144, #247, #232).

Thanks to @iccodes, @fsrodrig, @dyedfox, @MISTERNEGATIVE21, @martythedev-tech, @t1nk333r, @mrphonk, @Heus-Sueh, @mfilm77, @itsmunzir, @MiguelDebruyne and @choirib.

## [0.3.10] - 2026-10-13

- Tags in Omarchy's colors, shared with Dolphin. T tags the selection, 1 to 7 pick a color, the menus gain a Tags row and flyout, a TAGS section can show in the sidebar (off by default), and search finds files by tag, such as the red tag.
- Pasting a folder onto one with the same name can merge the two, and undo puts both back as they were.
- Hovering a drag over a folder can open it (off by default), lists scroll while you drag near their edges, names that a stick's exFAT cannot hold are fixed before the copy, and an image on the clipboard pastes as a file.
- A run card shows what a script, program or AppImage will run and asks before starting it (#174, @dedeanth; #71, @nate8199).
- Bulk rename edits every selected name at once in your terminal editor, with swaps, bad lines and undo handled (#183, @muellan).
- Archives take a password for 7z, refuse to extract onto a drive without room, and open ISO images and package files.
- Encrypted drives unlock and relock in Flea, and flea --unlock does it from a terminal.
- A new image flasher writes an ISO or disk image to a USB stick and verifies every byte.
- An unlocked encrypted volume appears in the sidebar with its eject mark (#200, @akitaonrails).
- Back and forward return the cursor to the row it was on (#235, @t1nk333r).
- Listing a phone or network share no longer holds up the rest of Flea (#144, @mfilm77; #247, @itsmunzir).
- A WebDAV share's breadcrumb shows the name you saved it under (#237, @bthome; #246, @aholbreich).
- A refused WebDAV sign-in says the server did not accept the password, and a failure is no longer guessed as a TLS handshake failure from the address (#238, @bthome; #241, @GreyforgeLabs).
- Unmount is offered on every mounted volume, so a mounted NTFS drive can be unmounted from the sidebar (#232, @MiguelDebruyne).
- NFS and SMB shares that the system mounts appear under NETWORK in the sidebar, beside the shares Flea mounts (#257, @citizen-why).
- The file picker takes a typed path (#191, @dyedfox; #206, @akitaonrails; #256, @karacas).
- A drop on the Shelf's edge rail lands even after the rail has opened the card (#255, @liri2006).
- Flea skips Vulkan drivers for graphics cards the machine does not have (#248, @t1nk333r).
- Properties shows a folder's size and item count (#172, @nerdislb).
- A thumbnailer installed outside /usr, such as one under ~/.local, now runs inside Flea's thumbnail sandbox (#171, @matirossi93).
- Quick Look on an image that cannot decode and has no thumbnail yet waits for the row thumbnail and draws it, instead of showing "This image could not be read." (#263, @kevinbsr).
- Quick Look works when Flea was started with a relative path (#290, @fishandsheep).
- A copy or move onto a FAT or exFAT drive goes on past links, special files and names it cannot hold, and names what it skipped (#271, @jotapesse).
- Moving a folder onto an rclone mount that refuses no-replace renames no longer fails, and the move copies across with progress, cancel and the journal (#282, @protoavatar).
- Replacing a file on phone storage, where there is no Trash, works and Undo restores the old file (#261, @kosmicus).
- Copy, move or link follows the keys held at the drop, not at the start of the drag (#259, @muellan).
- The "/" filter narrows the rows in Columns view too (#260, @demostenex).
- A Shift range made after a scroll starts at the lone selected row, not at the cursor (#286, @dyedfox).
- Ctrl+V and Shift+Insert paste the first line of the clipboard into the filter and search lines (#287, @dyedfox).
- A bare digit switches to that tab (#284, @joebaus).
- With hidden files sorted last, a click on a file picker column header keeps them last, as every view does (#291, @KelpyShades).
- Grid view's selection band starts from the margin between tiles (#292, @KelpyShades).
- Flea can remember the view mode of each folder (#293, @carldx).
- The file picker remembers its sort (#281, @pedrosatin).
- The window can fade its background alone, leaving text and icons fully opaque (#274, @erikrjohansson).
- The system disk's other partitions, such as a Windows or second Linux install, show in the sidebar and follow Show unmounted drives, while boot and recovery partitions and the one holding / stay hidden (#215, @AyushKr2003; #217, @fsrodrig).
- Dual view's divider can be dragged and remembered, Tab reaches the rail, and Right on a rail row ejects it.
- Redo is also Ctrl+Shift+Z, the Tags flyout stays open while you pick, and a multi-selection's menu row reads "Rename N items…".
- Muted text meets 4.5 to 1 contrast, and a row that errored shows its state in words.
- A newer navigation cancels a listing that has stalled, so a slow folder no longer holds up the one you went to next.
- Search shows ranked results as you type: f opens it, Esc returns to the folder and the row you were on, and Enter keeps the results.
- Quick Look zooms an image with + and -, 0 returns to fit, and the media strip gains a volume track (#208, @iccodes).
- Properties shows a video's codecs and bit rate, and a photo's camera, lens, exposure and capture time (#208, @iccodes).
- A damaged volume that will not mount says why, with the system's reason as the detail (@maeandrew).
- In a pane without focus, selected rows keep a muted fill, and the sidebar lights the place that holds the current folder.
- Dialogs, panels and menus fade in and out the same way, and a long dialog keeps its title and buttons in view while its body scrolls.
- Window corners follow a Hyprland config reload without restarting Flea.

### Known issues

- Deselect all is not in 0.3.10. There is no menu row or key for it, and Escape clears the selection instead (#164).
- Dragging a file onto Trash in the sidebar is not in 0.3.10. The Trash row has no drop target, so it moves to a later release (#235).
- Mounted ISO images do not appear in the sidebar yet. Unlocked volumes do, and image rows move to a later release (#200).
- The thumbnail stall reported in #268 is not fixed in 0.3.10. PR #268 changes only the thumbnail test harness.
- HFS+ eject could not be reproduced, so it is not claimed for 0.3.10 (#232).
- The memory growth and crash in #151 have not been reproduced; the report stays open.
- On a folder whose first row is a video the field run drew Flea's window about 28 ms after 0.3.9's, 530 against 502 ms on 2,000 mixed files and 541 against 513 on 1,700 (medians of 3 runs, with 0.3.10 launched first every time). Rerun with each version launched first in half of 10 runs, the medians are 502.5 against 502.5 ms on 2,000 files and 507.5 against 503.5 on 1,700. On 100,000 text files the field run had them level, 505 against 510.
- PCManFM's window appears first on all three folders (448, 420 and 416 ms), and in the field run Thunar's also appeared before Flea's on the two media folders (513 and 507 ms against 530 and 541).
- On the two media folders Flea's window uses 93.5 and 93.6 MiB, fifth for window PSS after Thunar, PCManFM, Nemo and Strata (34.2 to 87.5 MiB). On 100,000 files it uses the least, 80.7 MiB.
- On the media folders Thunar, and on 1,700 files Nemo, settle sooner and use less CPU than Flea, but the bench measured no thumbnail work from either, so those columns are not ranked.

Thanks to @dedeanth, @nate8199, @muellan, @akitaonrails, @t1nk333r, @mfilm77, @itsmunzir, @bthome, @aholbreich, @GreyforgeLabs, @MiguelDebruyne, @citizen-why, @dyedfox, @karacas, @liri2006, @nerdislb, @matirossi93, @kevinbsr, @fishandsheep, @jotapesse, @protoavatar, @kosmicus, @demostenex, @joebaus, @KelpyShades, @carldx, @pedrosatin, @erikrjohansson, @AyushKr2003, @fsrodrig, @iccodes and @maeandrew.

## [0.3.9] - 2026-10-11

- Theme colors draw again on Qt 6.12, where QtQuick's own Color type hid the Omarchy palette and left every view black (#276, @jfg96; #278, @AndreasDellrud; #285, @zigmoo; #289, @playGitboy).

## [0.3.8] - 2026-10-05

- Copy, cut and paste reach the system clipboard, so they work between two Flea windows and with other file managers (#203, @akitaonrails).
- A drag between windows moves within a drive, copies across drives, and says the verb it will perform; a drop from another app follows that app's action (#212, @shawnyeager).
- Drop modifiers held at lift: Shift moves, Ctrl copies, Ctrl+Shift links.
- Trackpad scrolling matches Finder's speed, coasts after the fingers lift, and stretches at a list's ends; the mouse wheel is unchanged.
- [ and ] switch tabs, and tabs move by key or by drag (#163, @muellan).
- A middle click on a folder opens it in a new tab, and Ctrl+Return does the same for the folder under the cursor (#219, @matt-shearing; #229, @alextakitani).
- F5 and Ctrl+R reload the folder and say how many rows changed (#197, @johnkattenhorn; #80, @avillagran).
- A slow second click renames, a single click can open, and the list keeps context rows around the cursor.
- Escape can go up a folder, off by default (#29, @herr-brandt).
- Copy as copies the path, name or URI of the whole selection, and Ctrl+Shift+C copies its paths (#189, @AksharP5; #188, @AksharP5).
- Invert selection on V (#164, @muellan).
- Permissions takes several rows at once and shows mixed values (#220, @muellan).
- Paste as links and Show original in the menus.
- Make executable for a script with a shebang, and Open in terminal from the background menu.
- Recent in the sidebar, off by default, and favorites reorder by drag (#99, @morgoth).
- The keymap sheet finds menu rows, places and recent files, and ? opens it in Trash too (#227, @bcosta19; #228, @bcosta19).
- Kind sort breaks ties by extension (#190, @markallisongit).
- A Shift range keeps the rows already marked (#209, @muellan).
- Rename starts on the first try (#170, @MISTERNEGATIVE21).
- Return and keypad Enter confirm the file picker under the Mac preset (#225, @pomartel; #240, @GreyforgeLabs).
- The file picker gains a grid view with thumbnails and remembers the view last used (#191, @dyedfox).
- Markdown renders in Quick Look and the preview column, with Source one key away (#204, @fsrodrig).
- Markdown draws aligned tables (one too wide for its pane scrolls sideways and never splits a word), task lists, footnotes, nested lists and quotes, math and Mermaid diagrams, and the HTML a README uses: centered headers, pictures and badge rows, details, kbd, sub and sup.
- Previews appear about ten times sooner on a single move, and Quick Look shows the cached thumbnail while the full image decodes.
- The mouse forward button retraces a back, and does nothing while Trash is open (#236, @t1nk333r).
- Columns view's side columns follow files created, renamed or deleted by other programs (#244, @muellan).
- Every open tab can come back with Last folder.
- A revealed auto-hide sidebar takes its click, and a click-away rename commit keeps the clicked row.
- A key pressed right after clicking a selected name runs alone, with no rename editor opening behind it.
- Menus and flyouts widen to their widest row, so a long label is no longer cut beside its key hint (#213, @AksharP5).
- Menus, flyouts and the sidebar draw no scrollbar and keep no room for one; in a menu the wheel and trackpad move the highlight.
- A hung NFS, SMB or other network share no longer freezes Flea: listings, previews and file operations on it answer within seconds, and a slow rename or new folder says it is still running and finishes on its own.
- Moving 1,000 small files to a USB stick confirms every file on the stick before its source is removed, in about 4.3 s against 6.6 s for 0.3.7 measured the same way on the same stick (medians of 18 runs each; the 9.62 s in 0.3.7's notes came from a different harness).
- Undo and redo stay quick after a long session: one operation reads and writes the shared undo history once.
- Partitions with no filesystem, and EFI and other system partitions, no longer appear in the sidebar (#232, @MiguelDebruyne).
- A folder rename on an NFS server that refuses no-replace renames works in place (#245, @akitaonrails).
- Kernel NFS and CIFS mounts, and FUSE mounts outside home, appear with the network places.
- Tested on ext4, btrfs, xfs, f2fs, exfat, vfat, NTFS and NFS: renaming to a different case works on FAT, exFAT and NTFS, a copy over 4 GiB to FAT refuses before writing, mount and permission errors say why, and the status bar names every filesystem.
- One button style everywhere: every dialog, strip and card button draws the same frame, hover, press and focus ring.
- A focused field draws its own frame in the theme accent, and so does a focused protocol chip in the Network dialog.
- Rename uses the list view's editor in every view.
- The terminal version's rename editor no longer paints terminal control characters from a file name (#239, @GreyforgeLabs).
- flea-git now updates on every release with flea and flea-bin.
- The test suites run headless on an Omarchy box with no display, on Qt's generic theme (#253, @nixfred).

### Known issues

- A new window maps about 35 ms later than 0.3.7 on a local folder and about 50 ms later on a USB folder, so PCManFM's window appears first on both (532 and 550 ms against 464 and 524, medians of 5 runs); the startup cost is the first item for 0.3.9.
- USB folders rank fourth for GUI PSS among the file managers measured (third in 0.3.7; 88.9 MB against 86.4 MB for 0.3.7 in the same run) and NAS folders third; PCManFM skips thumbnails on removable and network media, and Flea's floor is the Quickshell and Qt base.
- On the NAS, Strata settles with slightly less CPU (1.38 s against 1.44 s), as in 0.3.7.
- Quick Look's first Space on a Markdown document whose first screen is a table draws about 37 ms later than other documents (60 ms against about 23 ms), still ahead of Strata's 104 ms.
- The 5 GB memory growth and crash in #151 have not been reproduced; the report stays open.
- The NFS problem reported on 0.3.5 remains unexplained.
- The memory and CPU items deferred from 0.3.7 (List view memory, USB anonymous memory, the NAS backend's executable PSS, the driven navigation CPU cost and a 2-3 ms cached image-folder revisit) were not measured again for this release and move to 0.3.9.

Thanks to @akitaonrails, @shawnyeager, @muellan, @matt-shearing, @alextakitani, @johnkattenhorn, @avillagran, @herr-brandt, @AksharP5, @morgoth, @bcosta19, @markallisongit, @MISTERNEGATIVE21, @pomartel, @GreyforgeLabs, @dyedfox, @fsrodrig, @t1nk333r, @MiguelDebruyne and @nixfred.

[Unreleased]: https://github.com/thisisgm/flea/compare/v0.6.1...HEAD
[0.6.1]: https://github.com/thisisgm/flea/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/thisisgm/flea/compare/v0.5.2...v0.6.0
[0.5.2]: https://github.com/thisisgm/flea/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/thisisgm/flea/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/thisisgm/flea/compare/v0.4.3...v0.5.0
[0.4.3]: https://github.com/thisisgm/flea/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/thisisgm/flea/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/thisisgm/flea/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/thisisgm/flea/compare/v0.3.12...v0.4.0
[0.3.12]: https://github.com/thisisgm/flea/compare/v0.3.11...v0.3.12
[0.3.11]: https://github.com/thisisgm/flea/compare/v0.3.10...v0.3.11
[0.3.10]: https://github.com/thisisgm/flea/compare/v0.3.9...v0.3.10
[0.3.9]: https://github.com/thisisgm/flea/compare/v0.3.8...v0.3.9
[0.3.8]: https://github.com/thisisgm/flea/releases/tag/v0.3.8
