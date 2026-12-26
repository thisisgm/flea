# State compatibility with 0.3.12

The source of this inventory is tag `v0.3.12` (`f21789e56`). CONFIG, STATE, DATA and CACHE
mean the XDG homes, falling back to `~/.config`, `~/.local/state`, `~/.local/share` and `~/.cache`.
Empty variables use the fallback. 0.4.x adds two `ui.json` migration steps (`stateVersion` 4 in
0.4.0 and `menuVersion` 1 in 0.4.1, `src/uimigrate.rs`) and moves no existing file; files new in
0.4.x are marked in the table.

`tests/state-compat.sh` replays the frozen files in `tests/compat/state-v0312.json`. The files
were produced by the source-built old executable in a marked sandbox using the listed writers.
The fixture records exact bytes and reader output, with only its sandbox root substituted.
Reads must leave all captured files byte-for-byte unchanged. It also reads malformed,
non-object, structurally foreign, unparsable, and future-version documents. Each shelf state file,
`ui.json`, picker reply, and installed plugin manifest survives a real GPUI-child launch and the
first writer attempt byte for byte, except a `ui.json` that is not a JSON object, which the first
write keeps as `ui.json.broken` and replaces as 0.3.12 did. An empty or blank `shelf.json` is an
empty pile, as 0.3.12 read it. A cache entry that is empty, cut short inside its writer's own
format line, or damaged after that line is a miss that the next write replaces, as 0.3.12 did.
Unsupported state reads as defaults in memory; writers refuse it with the path and a reason.

| Path | Format/version | Owner and access | Coverage or GUI responsibility |
| --- | --- | --- | --- |
| STATE/flea/ui.json | JSON, `stateVersion` 4, `menuVersion` 2, `emptyVersion` 1 and `nearbyVersion` 1 (migrates `stateVersion` 3 from 0.3.12 via `src/uimigrate.rs`) | Rust Store persists; GPUI and TUI consume | Fixture pins settings, keys preset, `favourites`, `lastPath`, `lastTabs`; 0.4.0+ additions are recorded in `tests/compat/v0400-deltas.json` |
| STATE/flea/ui.json.lock | flock, no schema | Rust synchronization | Captured and retained |
| STATE/flea/ui.json.broken | legacy verbatim backup, no schema | Rust Store writes it as 0.3.12 did: a ui.json that is not a JSON object is copied here, synced, then replaced by the defaults plus the patch | uistate suite and Store tests pin the backup bytes; foreign or newer-version objects are still refused unchanged |
| CONFIG/flea/view.json | legacy hiddenCols/uiScale JSON | Rust read-only fallback while ui.json is absent | Existing uistate migration suite; GPUI uses Store rather than a second migration |
| CONFIG/flea/keys.toml | TOML user keymap (absent in 0.3.12; added in 0.4.x) | Optional user-authored file; GPUI reads and watches it (`src/keys/user.rs`, `crates/flea-gui/src/window/user_keys.rs`) | Overrides built-in and plugin actions on top of the embedded `keys.toml` and `ui.json.keys` preset |
| separate tab/history files | absent | Tab folders/index persist inside ui.json; navigation stacks are in memory | GPUI tabs restore from `ui.json` |
| CONFIG/gtk-3.0/bookmarks | GTK URI and optional label, unversioned | GPUI rail/places and Rust shelf places read/write via XDG CONFIG (like GTK) | 0.3.12 QML read `HOME/.config/gtk-3.0/bookmarks` directly, so the two paths differ only when `XDG_CONFIG_HOME` is non-default |
| DATA/recently-used.xbel | desktop XBEL | Desktop writes; GPUI reads only | Browser and picker Recent views read it; Flea has no writer |
| file user.xdg.tags xattr | comma-separated names, unversioned | Rust backend reads/writes | Fixture drives the old settags writer and new tagstates reader; no XDG tag database |
| persisted search index | absent | Rust session memory only (`u32` row-index bound in `Index::push_name`, `src/backend/searchindex.rs`; up to `u32::MAX` entries, reserving `EMPTY = u32::MAX`, replacing the 0.3.12 200,000-entry cap) | GPUI search reuses the backend |
| STATE/omarchy/flea-shelf/shelf.json | unversioned JSON items | Rust CLI writes; plugin and GPUI read | Fixture add/pin/clear/restore; GPUI shelf rail consumes the same rows |
| same directory/shelf.json.lock | flock | Rust | Captured |
| same directory/drags.json, drags.json.lock | unversioned JSON drags with tokens/identities; flock | Rust drag writer/redeemer | Fixture covers `drag-begin`; live token expiry/identity replay is outside the replay fixture |
| same directory/piles.json | unversioned JSON, newest five piles | Rust clear/restore/piles | Fixture writer and read |
| same directory/summon.json, summon.lock | unversioned JSON counter; flock | Rust toggle writes; plugin reads | Fixture toggle; GPUI shelf consumes counter |
| same directory/undo.json, undo.lock | unversioned move identities; flock | Rust move/undo | Fixture covers shelf move writer; same-inode undo is covered outside the replay fixture |
| same directory/dests.json | unversioned JSON, newest five destinations | Rust shelf transfer writes and places reads | Fixture shelf move writer; destination reader remains in existing shelf tests |
| same directory/reply.json | transient picker response JSON | GPUI picker writes; Rust shelf/flash chooser reads/removes | Picker publishes the reply before child exit |
| same directory/archives/shelf-date[-n].zip | ZIP user archives, unversioned | Rust shelf zip publishes and adds to pile | Fixture shelf zip writer; persistent user content, never disposable cache |
| same directory/cancel | cancel plus newline | Rust CLI writes; transfer polls | Fixture cancel |
| STATE/flea/recovery/*.review, *.review.part while one is written | framed JSON records, header version 1 (version 2 when a same-folder claim is logged) | Rust durable Trash recovery; a killed writer's `.part` claimed nothing and is removed at the next recovery | Existing recovery tests reject foreign versions |
| DATA/Trash/files and info | freedesktop payload and .trashinfo | Rust backend reads/writes | Existing Trash suites; no format change |
| CACHE/thumbnails/large/*.png | freedesktop PNG Thumb metadata | Rust thumbnail cache; GPUI consumes path | Existing thumbs suite; GPUI media views consume the returned path |
| CACHE/thumbnails/fail/flea/*.png | PNG failure metadata, X-Flea-Table | Rust | Existing thumbs suite |
| CACHE/thumbnails/flea-html/*.png and .deps | html-v3 key; dependency JSON version 1 | Rust HTML preview | Existing html-preview suite |
| CACHE/flea/raw/*.jpg | source-mtime-stamped JPEG, unversioned | Rust extraction | Existing raw-fixture suite |
| CACHE/flea/fonts/*.png | sample-keyed PNG, unversioned | Rust fontlook | Existing fontpane suite |
| CACHE/flea/pdf/pid/* | session-private PDF copies | Rust pdfcopy | Existing preview-pdf-flow suite |
| CACHE/flea/office/*.pdf and fail/flea/*.txt | source-mtime-stamped PDF/failure text | Rust officepdf | Existing media/preview suites |
| CACHE/flea/figures/key/manifest, math.bc, mermaid.bc | flea-figures 1 manifest, engine-specific bytecode | Rust figure compile | Existing figure-warm tests; stale engine keys remain misses |
| same directory/key.lock, key.failed, temporary generations | build coordination/failure markers | Rust | Existing figure-warm tests |
| CACHE/flea/figures/svg/*.svg | flea-figure-svg 4 framed key and SVG | Rust figure-store get/put/known | Format-1 entries miss and can be replaced by a new render; document source and captured input bytes remain unchanged |
| CACHE/flea/prefetch | flea-prefetch 2, byte ranges; the window adds its binary to the launch line | Rust launcher reads; window or backend records. An older Flea reads the ranges and leaves the longer launch line in place | Existing prefetch tests; production prewarm remains disabled |
| CACHE/flea/icd-filter | flea-icd-filter 1, boot/GPU/manifest fingerprint and disabled ICD names | Rust launcher reads/writes (`src/icdcache.rs`); an unknown header or changed input is a miss that runs the full sysfs walk | Existing icdexclude/icdcache tests; never overrides operator Vulkan env variables |
| CACHE/flea/vulkan-probe | Legacy 0.3.12 flea-vulkan-probe 1, fingerprint/device rows | Retained legacy cache file | The GPUI launcher does not read or write a Vulkan probe cache |
| Atomic-write scratch and decode work directories | target.pid.tmp, .flea-work-*, .flea-*.png, RAW/office/prefetch/Vulkan scratch | Rust writers; interrupted writers may retain them | Existing subsystem cleanup tests; never reinterpret as saved preferences |
| CONFIG/mimeapps.list | freedesktop INI | Rust default claim/release | Existing modes/filemanager1 suites |
| DATA/dbus-1/services/org.freedesktop.FileManager1.service | D-Bus INI, ownership comment | Rust default claim/release | Existing filemanager1 suite |
| CONFIG/xdg-desktop-portal/portals.conf and desktop-portals.conf | INI preferred FileChooser key | Rust chooser claim/release | Existing portal suite |
| CONFIG/hypr/bindings.lua | Lua with marked blocks | Rust default/picker blocks (written); shelf bind (read only) | Existing defaults/chooser tests |
| CONFIG/omarchy/plugins/io.github.thisisgm.flea-shelf/** | plugin manifest schemaVersion 1 and payload | Rust settings toggle installs; bar reads | Existing shelfplugin tests |
| CONFIG/user-dirs.dirs, CONFIG/flea/scripts/* | XDG assignments; script files | Shared read-only inputs | GPUI rail, scripts, and capture read existing sources |
| DATA/applications, icons, thumbnailers | desktop entries, icon assets, thumbnail specs | Shared read-only inputs | Backend and GPUI icon/handler loaders |
| CONFIG/flea/colors.toml | TOML palette in Omarchy format (absent in 0.3.12; added in 0.4.x) | Optional user-authored file; GPUI and TUI read and watch it | Active when `~/.local/state/omarchy/` is absent, before KDE, GTK, and portal fallbacks |
| CONFIG/flea/plugins/<id>/manifest.json and .sources/<id> | Plugin manifest JSON and source metadata | Rust plugin manager (`src/backend/plugins.rs`) installs, updates, and removes; GPUI and backend read | Installed plugin manifests survive launch unchanged; schema is in `docs/plugin-protocol.json` |
| STATE/flea/portal-appearance | `flea-portal-appearance 1` cache (absent in 0.3.12; added in 0.4.x) | GPUI writes (`crates/flea-gui/src/presentation/portal.rs`, format in `src/desktop_theme.rs`); TUI reads (`src/tui/theme_source.rs`) | Caches XDG desktop portal appearance settings for the TUI when `~/.local/state/omarchy/` is absent |
| STATE/flea/fc-match-monospace | `flea-fc-match 1` font cache (absent in 0.3.12; added in 0.4.x) | GPUI reads/writes (`crates/flea-gui/src/presentation/face_cache.rs`) | Caches resolved monospace family keyed by fontconfig inputs |
| STATE/flea/default-dock.txt | Plain text with ownership comment and replaced dock app ID (absent in 0.3.12; added in 0.4.x) | Rust default claim/release (`src/omarchydock.rs`) | Undo record for the Omarchy dock pin swapped by `flea --default` |
| STATE/flea/default-icons.txt | Plain text with ownership comment, then `<set>/<file> <sha256>` per line (absent in 0.3.12; added in 0.5.0) | Rust icon claim/sync/release (`src/omarchyicons.rs`) | Names the Omarchy icon templates Flea wrote; an unlisted or edited template is the user's |
| STATE/flea/default-icons.off | Plain text marker, presence only (added in 0.6.x) | `flea --icons off` and `flea --default off` write it; `flea --icons` and `flea --default` remove it | Stops the launch sync; an older Flea ignores it |
| STATE/flea/default-icons.pending | Plain text with ownership comment, then `<set>/<file> <sha256>` per template about to be written (added in 0.6.x) | Rust icon claim/sync/release (`src/omarchyicons_store.rs`) | Left by a run cut off before `omarchy-theme-set-icons`; the next run takes over the templates that match it, redraws and removes it |
| Omarchy current theme and toggle files | Omarchy-owned formats | GPUI and TUI read, never Flea-owned persistence | Theme loader follows Omarchy palette and appearance files |
| CONFIG/DATA Vulkan manifests/settings | Vulkan JSON | Rust absent-vendor filter reads only | Existing ICD filter tests; GPUI launch adds no display pin |

There is no separately versioned QML settings format to translate: `ui.json` is shared Rust-owned
persistence. GUI surfaces consume the existing backend persistence rather than introducing a second
migration.

The replay fixture is deliberately bounded: cache generators, durable recovery writers, live drag
identities, and external desktop registrations stay outside this frozen 0.3.12 replay (tested in
their own subsystems where noted in the table above). The unknown-file write guards also cover
shared undo, Vulkan and page-prefetch records, GVFS runtime publications, figure generations and
SVG entries, HTML dependency sidecars, and render cache payloads. Cache misses still run the live
path but do not authorize replacing an unsupported document. Eviction keeps those documents as
well. Known older schemas retain their existing readers and writers; unversioned shelf formats
accept their historical shape and refuse a newly stamped schema.
