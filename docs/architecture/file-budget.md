The Commander pane keys add six generated rows to `ui/js/Keymap.js`, moving its ceiling from 437 to 443 lines.

The GUI Fuzzy Jump bindings add four generated rows to `ui/js/Keymap.js`, moving its ceiling from 433 to 437 lines.

The GUI Command palette binding (`Ctrl+Shift+P`) adds one generated row to `ui/js/Keymap.js`, moving its ceiling from 432 to 433 lines.

The Commander keybinding preset adds twelve generated rows to `ui/js/Keymap.js`, moving its ceiling from 420 to 432 lines.

The GUI Swap panes binding adds one generated row to `ui/js/Keymap.js`, moving its ceiling from 418 to 419 lines.

The shared Quick Look backdrop binding adds one generated row to `ui/js/Keymap.js`, moving its ceiling from 417 to 418 lines.

The two GUI Go to Home folder bindings move the generated `ui/js/Keymap.js` ceiling from 415 to 417 lines, measured with `wc -l`. The file is regenerated from `keys.toml` by `tools/flea-keymap-gen`.

The shared Grid selection keys add three generated lines to `ui/js/Keymap.js`: the Shift+Left and Shift+Right bindings and their mirrored sheet pair. Its exact recorded ceiling moves from 412 to 415 lines, measured with `wc -l`. The file is regenerated from `keys.toml` by `tools/flea-keymap-gen`; generated rows and their presentation stay together. No code or comments were compressed, and the global limits remain unchanged.

The Carry hand-off adds four dispatch composition lines to `crates/flea-gui/src/window/events_ipc.rs`, raising its recorded ceiling from 433 to 437 (`wc -l`). The wire format, peer transport, token lifecycle and landing authorization remain in separate file_clipboard modules below 400 lines. This keeps the internal Carry calls ahead of the ordinary reader fallback without compressing code or changing the global limit.

The Settings row observer moves from `ipc/settings.rs` into `ipc/settings_rows.rs` before adding its existing error and action values to the read-only model. All previous fields and resolutions stay identical. This keeps both files below 400 lines without changing a ceiling. The single-item Rename dispatch uses the existing menu snapshot and fits delivery.rs's recorded 423-line ceiling. The panel's existing store replacement moves into `panel/store.rs` before restoring the external Favorite cursor rule, keeping `panel.rs` below its recorded 421-line ceiling without increasing it.

Menu validation refusals pass the backend's precise error to the status line through the existing outcome routing and retirement path; an external action caller still receives the generic refusal. This adds six lines to `crates/flea-gui/src/g2/context_menus/delivery.rs`, raising its exact recorded ceiling from 417 to 423 (`wc -l`). The scoped increase keeps one refusal in the visible error queue instead of placing the detail behind a generic error. The global cap is unchanged, and no code or comments were compressed.

The cohesion owner fix records `crates/flea-gui/src/window/events_ipc.rs` at 433 lines, up from 429, for the explicit overlay order and the additive preview-column lane beside the existing adapter composition. `crates/flea-gui/src/window/dispatch/mod.rs` moves from 406 to 408 for registration of the separate owner-routing regression module. `crates/flea-gui/src/window/dispatch/openwith_tests.rs` moves from 447 to 449 for its separate retained-frame lifecycle regression module registration. These files do not absorb the implementation or test bodies. Global limits remain unchanged.

The painted control observers add the owner adapter ahead of the window's fallback adapters in `crates/flea-gui/src/window/events_ipc.rs`, moving its recorded ceiling from 425 to 429 lines (`wc -l`). The implementation stays in separate modules; these four lines preserve dispatch precedence beside the existing adapter list. `crates/flea-gui/src/grid/element/paint.rs` moves from its recorded 444 to 463 lines for the receipt written only after a successful SVG submission: the exact row, slot, ink, opacity, cursor and cut state stay beside that submission. The JSON projection is separate in `row/language_capture.rs`. Global limits remain unchanged.

The COMPOSE-I50 join records four exact composed ceilings from `wc -l`: `src/backend/mod.rs` 407 and `crates/flea-gui/src/window/dispatch/fileops.rs` 411 (rustfmt) carry the localized New Folder base beside M3's creation request, `crates/flea-gui/src/g2/settings_pages/panel.rs` 421 holds the Settings text input session, and `crates/flea-gui/src/window/dispatch/openwith_tests.rs` 447 declares the Open With input-method tests. Global limits remain unchanged; no code or comments were compressed.

FX-SEARCHKEEP records `src/backend/run.rs` at 1286 lines, up from 1280, and `src/backend/mod.rs` at 408, up from 407 for the module declaration. The six added dispatch composition lines preserve the source Search listing before index mutations, dispatch the optional remap request and invalidate the snapshot when the session closes. Identity lookup and snapshot ownership live in `src/backend/searchremap.rs`; frontend restoration lives in `crates/flea-gui/src/window/search_keep.rs`. Global limits remain unchanged, and no code or comments were compressed.

The final PLUGIN-ACTIONS join records exact composed ceilings: `crates/flea-gui/src/g2/context_menus/delivery.rs` 403, `crates/flea-gui/src/g2/context_menus/join.rs` 453, `crates/flea-gui/src/window/events_ipc.rs` 419. The additions retain root menu retirement and IPC behavior beside reviewed external-action dispatch. Global limits remain unchanged.

The COMPOSE-M3 plugin-family integration records exact composed ceilings from `wc -l`: `src/backend/mod.rs` 406, `crates/flea-gui/src/g2/context_menus/join.rs` 451, `crates/flea-gui/src/g2/settings_pages/panel.rs` 419, `crates/flea-gui/src/state.rs` 404, `crates/flea-gui/src/window/selection_preview_load.rs` 415. These combine the supplied plugin packets with the current menu targets, scaled Settings and preview owners. Parent-only debt is classified separately in the integration evidence. Global limits remain unchanged; no code or comments were compressed.

U-OPENWITH-MULTI (SU-openwith, COMPOSE-M4) declares `mod menu_many` in `src/backend/mod.rs`, recorded at 407.

The VF-3 drag-cue join adds the column target snapshot to its existing composition. Its exact scoped ceiling is `crates/flea-gui/src/window/columns_render.rs` 406 lines, re-derived with `wc -l`; the global 400-line cap is unchanged. The growing track painter is split into its existing Element policy and a separate paint unit. The Columns Element now fits the global cap, so its old exception is removed. The drag lifecycle now lives with its owner, and the drag join fits the global cap.

PLUGIN-KEYS records three small composition ceilings, measured with `wc -l`: `crates/flea-gui/src/g2/settings_pages/panel.rs` 402, `crates/flea-gui/src/state.rs` 401 and `crates/flea-gui/src/window/settings/apply.rs` 402. The added state carries the user key file, and its settings callback refreshes conflicts when the active preset or plugins change. The new parser and key-preview code live in their own files. Existing code is not compressed or moved to hide the count, and the global 400-line Rust cap is unchanged.

Document paging adds four GUI context rows to generated `ui/js/Keymap.js`, taking its exact ceiling from 393 to 397 lines, re-derived with `wc -l`. F and B extend their existing rows to the preview and PDF contexts. The global limits are unchanged.

The scoped canonical-format repair records four small formatting overages at picker view 407, rail Element 401, rename field 401 and preview selection 406. The SVG fixture's former actual-parent failure was 700 lines; its reviewed staging source and formatting now total 463, so its recorded ceiling ratchets down to 463. All five exact ceilings preserve executable ratcheting; no code is compressed.

The actual-train rehearsal includes the approved staging ancestors that precede Stage13. Their newly exposed small composition overages retain exact per-file ceilings: menu rows tests 1095, watch 556, JS keymap tests 414, preview loading 414, Columns review tests 409, places producer 402, operation cards 402, operation shell blocks 410, drag join 404, picker parity tests 416, tab bar 696 and the g1-06 Element fixture 402. Larger growth moves to opener entry points, rename refusal cases, jobs input cases, operation job state, header rendering, pane failure handling, input motion cases and path rendering. These mechanical moves preserve the original owners and assertions. Actual-parent-identical failures remain explicit, and the global limits do not change.

The Stage13 landing correction retains exact scoped composition ceilings for the small overages in the already reviewed union: rail tests 415, events 405, navigation 408, rail join 411, search join 403, search tests 468, Columns element 421, menu element 408, picker route tests 401 and list owner 411. These files are byte-identical to frozen Stage13 tree `a647d05fe2da8eecab65a60bc0916f9ea71abe1c`; the existing per-file ceiling mechanism records their exact counts. Larger new ownership growth moves into filter input routing, sort inline tests and three mounted test units. No behavior or assertion is removed, and the global 400-line Rust cap stays unchanged. Parent-identical budget debt remains explicitly red rather than being added to this exception list.

## File budget

The OPR sandbox-capability guards add three lines to each of ten contents review tests. The exact scoped ceiling for `src/backend/contents_review_tests.rs` is 476 lines, measured with `wc -l`. Every test still runs in full on namespace-capable hosts, and the global 400-line cap stays unchanged.

The RAW3 join onto the 0.3.11 stage records the merged `wc -l` ceilings at `src/backend/metareq.rs` 541, `src/backend/menu_actions.rs` 674, `tests/js/facts.js` 415 and `ui/js/Facts.js` 402. `ui/MenuActionDialog.qml` crosses the unchanged 400-line cap at 402 for the initial photo facts combined with the deferred file facts, each pair drawn once in the board's order; its scoped ceiling is the merged count. No code or comment was compressed to meet a cap.
The same join keeps all 66 stage Properties checks and all 7 RAW3 checks, then adds 4 checks for duplicate pairs, approved values and deferred completion of missing facts, and 8 checks (2 for each of a partial ISO, a partial camera, complementary fields and conflicting fields) that the immediate and deferred photo facts merge field by field before each pair is drawn once, so `tests/menu-contents.sh` expects 85. Both lint profiles retain their allowance counts, source text, symbols and reasons, with the `ui/MenuActionDialog.qml` reads one line lower (body 325 to 326, root 328 to 329 and 342 to 343). The 169 first-frame units still sum to 1,628,263 bytes; the changed RAW3 UI units are deferred, so `tests/startup-units.txt` stays unchanged.

Qt 6.12 sequence handling adds `js/Lists.js` to the first-frame unit list. The merged 169 units sum to 1,628,263 bytes, re-derived with the `wc -c` sum used by `tests/startup-objects.sh`, from 1,627,754 bytes over 168 units. The added helper contributes 455 bytes and the Menu.js and MarkdownPrepared.js changes 54 bytes; the deferred menu-only units stay outside the first frame. The shared list test changes sequence recognition in Compare and nested Markdown readers. The `ui/js/Menu.js` ceiling moves from 502 to 503, re-derived with `wc -l` for its helper import. The 26 existing `QuickLookPrepare.qml` lint allowances move one line for the same import; their source text, symbols, reasons and counts are unchanged.

The shared XDG directory reader is `ui/UserDirs.qml`, 25 lines, replacing the rail and picker readers; `ui/js/UserDirs.js` holds the existing parser without importing menu code. `ui/ColumnsArea.qml` moves from 572 to 576 lines for re-asking drawn columns when those directories change. The first-frame unit inventory adds UserDirs.qml and js/UserDirs.js and its summed source ceiling is 1,630,789 bytes, re-derived from the listed files with their current byte counts.
`tests/columnsfilter.qml` moves from 402 to 403 lines for the backend stub's codeResult signal, matching the Markdown preview connection.
`ui/PickerWindow.qml` moves from 812 to 813 lines for resolving each requested folder's sort while keeping the held rows' sort mark stable between requests.

Columns landings retain their answered peeks and bound changing ancestor slots through the existing swap timings.
The scoped ceilings are re-derived with `wc -l`: `ui/ColumnsArea.qml` 590, `ui/ColumnPane.qml` 461 and `tests/columnsfilter.qml` 403.
The filter fixture declares the backend's `codeResult` signal so the Markdown preview keeps its strict log check.

The land235c review fixes re-derive the `ui/Row.qml` ceiling from 458 to 459 and `tests/rowcost.qml` from 417 to 438 with `wc -l`. The row's completion handler loads a cue that was active from creation, and the construction probe requires both initial clipboard marks and an initial move cue. Global limits stay unchanged.

The land235b shared-cue deferral re-derives the `ui/Row.qml` ceiling from 496 to 458 with `wc -l`. The cue and clipboard mark move into `ui/RowDropTarget.qml`, loaded by URL only while drawn; the global limits stay unchanged.

The Drag to Trash merge on the 0.3.11 stage re-derives two ceilings with `wc -l`: `ui/js/Drag.js` 349 to 357 for the listing-generation field after the existing lift bits, and `ui/Sidebar.qml` 713 to 709 after its Trash delegate moves into `ui/RailTrashRow.qml`. Global limits stay unchanged.

The plugins request and the ui.json plugins map move these scoped ceilings, each re-derived with `wc -l`: `src/backend/proto.rs` 489 to 491 and `src/backend/run.rs` 1148 to 1150 for the request variant, parse, dispatch and row-count arm; `src/uischema.rs` 597 to 601 for the default, the rule, its schema row and the key list assertion; `src/uistate.rs` 849 to 853 for the check, apply, merge and fit arms. The map's own rules live in `src/uiplugins.rs` and the request in `src/backend/plugins.rs`, both under the soft budget. Global limits stay unchanged.

The document-view state test keeps `src/uistate.rs` at 849 lines (`wc -l`) to cover fresh defaults with no view leaves, loading retired Markdown and HTML leaves unchanged, unrelated patches preserving them and refusal to patch either retired leaf.

The HTML still-image request moves these scoped composition ceilings, each re-derived with `wc -l`: `src/backend/proto.rs` 471 to 473 and `src/backend/run.rs` 1114 to 1116 for the request variant, parse, dispatch and row-count arm; `src/backend/sandbox.rs` 399 to 401 for the companion wrapper export; `src/uischema.rs` 570 to 572 for default assertions covering both retired view leaves, with DEFAULTS and PREVIEW identical to 723b235c8; `ui/Backend.qml` 597 to 606 for the HTML signal and tokenized request with optional viewport height; `ui/Preview.qml` 1011 to 1007 and `ui/PreviewColumn.qml` 553 to 559 for the shared lazy loader target, transient Quick Look flip and HTML failure route; `ui/ViewState.qml` stays at 549 without document-view accessors; and `ui/Ipc.qml` 985 to 986 for the HTML observer. The HTML renderer, cache, jail argv and lazy UI bodies live in their own files below the soft budget. The preview key fixture moves from 320 to 328 lines for HTML routing and the transient-state assertion; the Markdown state fixture stays at 474 and pins column independence. The Markdown render fixture is 893 lines after replacing segment checks with mark, name, count, close geometry and keyboard assertions. Global limits do not change.

COPY-TRASH on the 0.3.11 stage moves the `src/backend/trashbrowse.rs` ceiling from 900 to 1025 (`wc -l`) for the approved typed refusals, per-item damaged-record failures and backward target naming, retaining the stage's newest-first listing and membership checks.
The same port moves `src/backend/trashdelete.rs` from 938 to 965 (`wc -l`) for the approved outcome wrappers and cleanup logging, with the failed child put-back logging credited once to this port.
Copytrash5 raises `src/backend/trashdelete.rs` from 965 to 984 (`wc -l`) for truthful record completion outcomes, preserving the first claim refusal after rollback and logging cleanup failures, plus stable temporary-folder paths.
Copytrash6 raises `src/backend/trashdelete.rs` from 984 to 987 (`wc -l`) to retain the metadata claim's OS error kind and request confirmation again when its file disappeared, preserving the rollback and other claim diagnostics.

Compare for marks outside the held window records the merged ceilings at `ui/PaneMenuActions.qml` 527 and `src/backend/menu_actions.rs` 658: the menu snapshot's selected kinds, the row refresh that offers Compare once the snapshot answers and the inspected kinds in the snapshot reply join the existing menu changes, each re-derived with `wc -l`.

xw6 adversarial fixes retain the tab handoff detail and exact payload paths. Each lift
captures a stable tab identity and its source pane until acknowledgment or the existing
15-second deadline. Accepted lifts wait for pane settlement beyond that deadline, and source
closures wait for a held strip reorder to finish; pending receiver drops are refused without acknowledgment. A desktop
tear-off uses the same acknowledgment after its initial folder lists. The geometry query
restarts for the latest overlapping lift, from either its process exit or its stream end.
The tear-off variables `FLEA_TAB_SOURCE_PID`, `FLEA_TAB_CURSOR` and `FLEA_TAB_TOKEN` reach only the window a
tear-off starts: `src/tearoff.rs` drops them from the terminal and opened-program launchers, and `Tabs.freshLaunch`
drops them from the new-window launch.
The `wc -l` ceilings are `ui/TabBar.qml` 607, `ui/js/Tabs.js` 723, `ui/Pane.qml` 993,
`ui/WindowBody.qml` 635 and `ui/boot/fleatab.qml` 50, with merge-base comments kept verbatim with their original
line breaks. `tests/js/tabs.js` is 686: the hunt cursor-name checks join the existing
no-such-tab, navigation acknowledgment and captured tear-off token checks, and the new-window check, the
two geometry hook orders and the hand-off name comparison add to them.
The cursor handoff uses held rows or the existing name-only locate request, then fetches
only its destination window; desktop tear-off carries the filename through the launch
environment. `ui/PaneWire.qml` is 539, `ui/js/Drag.js` 372 and `tests/js/drag.js`
427, for the locate reply route and percent-encoded drag source field with bounded
legacy shapes. The Columns floor uses the same loading refusal and dropPath as List and Grid.
The test fixture loads shipped QML function bodies and the geometry query's exit and stream-finished
hooks, so cancel, completion, acknowledgment and restart assertions exercise the actual transitions.

xw6 round 13 records commit `5b91e7bd`: `ui/TabBar.qml` 569 to 588 for the sibling drag source, source
geometry snapshot and shared own-return path. `ui/js/Tabs.js` 672 to 686 adds the pure
catcher outcome decision using the existing insertion math. Geometry query plumbing
lives in `ui/TabDragGeometry.qml`, below the soft budget; no global limit changes.

The deferred-row queue moves one ceiling: `src/backend/thumbreq.rs` 448 to 454 for the `queue_row`, `cancel_row` and
`report_done` bookkeeping, then to 457 for pumping before the cap check and passing the wire to the shared pump, then to 464 for `cancel_all`, the
cancel-everything arm the dispatcher and its regression share.
`src/backend/thumbdefer.rs` is 93 lines for the FIFO, returned-job accounting and its forced stale-room regression;
`src/backend/thumbdefer_tests.rs` is 273 for the request, cancellation and freed-room regressions, with a queued-row cancel
that admits the oldest waiting row at once and a cancel-everything that takes every waiting row. The `State` field
adds 2 lines to `src/backend/state.rs`; the `run.rs` call sites are net-zero lines. All counts are re-derived with `wc -l`.
The Quick Look volume track moves four ceilings, each re-derived with `wc -l`: `src/uischema.rs` 502 to 503 for the
`preview.volume` default and its `Count(0, 100)` rule, `src/uistate.rs` 674 to 704 for the two tests that pin a stored level
and a refused patch for anything but a whole level, `ui/ViewState.qml` 536 to 539 for `mediaVolume` and `setMediaVolume`,
and `ui/Preview.qml` 739 to 744 for the volume track handle and the strip's hide timer waiting out a held seek or volume
press. The new `tests/mediastrip-volume.qml` is 390, for the track width, accessibility step and held-press legs.

`tools/flea-file-budget` scans `src`, `ui`, `shelf` and `tests` for `.rs`, `.qml`, `.js` and `.mjs`
files (`.mjs` takes the JS budgets). Rust and QML get a 250-line soft budget and a 400-line hard cap; JS gets 200
soft and 300 hard. Going over the hard cap fails the tool; going over the soft budget
only warns. The md3 Markdown rhythm harness recorded `tests/markdown-render.qml` at 493 lines;
its marker-baseline follow-up raises that one scoped ceiling to 628 for two-size painted-baseline
and adjacent-item geometry checks, with the details beside the md3 paragraph below.
`tests/rename-cost.qml` is recorded at 482 lines: its per-key census (frames, replies, selection bumps, delegates
built, destroyed and rebound, row field reads) runs for each rename end in all four views and cannot split from the one
real WindowBody it drives.
`tests/js/runfile.js` is recorded at 313 lines, from 305, for the extensionless-program check. Such a program
reaches the card under either icon mark, pinned at `Nav.openCursor`.
`ui/GridArea.qml` is 665 lines by `wc -l`, its recorded ceiling (moved from 663 for the `viewTop()` helper and its comment, which keeps the viewport top at `contentY - originY` for the drift check and `coversCursor`); the column and row-count handlers restart that drift check with `coalesce.restart()`, so a resize that re-flows the tiles asks for the window they draw without waiting for a scroll.

`tests/csv-preview.qml` is recorded at 520 lines by `wc -l`: one real-backend harness drives every CSV and TSV case (record-aligned
jumps, first-screen continuation, capped replies, plain line counts and the drawn Quick Look elision) over one fixture
set, including the record-ordinal regressions and two-row quoted fixture checks; splitting it would start a second backend per file.
The budget is a smell detector, not a target, and **it is not a reason to refactor a
stable file**. Three files cross the hard cap purely as arithmetic of a clean merge for 0.1.4, with
no conflict and no new code: `ui/ChromeBar.qml`, `ui/Sidebar.qml` and `ui/Row.qml`, the last by a
single line. `ui/NetworkMounts.qml` was a
third until its own reconciliation extracted `authFailure` to `ui/js/Errors.js` and brought it to
398, so it is not listed. They
are listed in `tools/flea-file-budget` as known exceptions so the tool still fails on anything
else, and each prints its own line rather than being hidden. The view fixes of 2026-09-07 took
`ui/NetworkDialog.qml`, `ui/Ipc.qml`, `ui/Pane.qml` and `ui/PreviewColumn.qml`, all already at the
cap, 2 to 6 lines over each (overlay sinks, the column player in its frame, per-view IPC readers,
the columns thumbnail relay); they are listed the same way, as 0.1.6 exceptions. Every count below is
`wc -l` on the file, and every test-module count runs from its `#[cfg(test)]` line to
the end of the file; run the tool rather than trusting these if the two disagree. **Three of them
had gone stale by a whole plan and were re-derived from `wc -l` in Plan 5 Task 5a**, so when you
touch a file here, re-derive its count from the artefact rather than adjusting the nearest
number.

mga round 1 records `src/backend/opsdispatch.rs` at 2204 and `src/backend/opsreq.rs` at 551
after deleting the obsolete slow-link lifecycle and its duplicate landing. `src/backend/run.rs`
is 662: its test-only `adopt` is gone, and the held-link regression now drives the production
request dispatcher here, checking read responsiveness, the operation slot, completion and undo.
Each ceiling is re-derived with `wc -l`; `src/backend/proto.rs` is 363, below the 400-line hard cap,
so its unused recorded exception is removed. Global limits stay unchanged.

The FAT card's Rename reaching the names inside a copied folder records `src/backend/durable.rs` at 803 (the
`rename_fat` field and its comment, lines 224 to 225) and `src/backend/opsreq.rs` at 617 (the line that sets it from
the policy, 289, and the one that journals it on the copy steps, 493), each re-derived with `wc -l`; `Durability` is the one per-operation object every copy
already carries down to `copy_dir_entries`, so the flag rides it rather than a new `Progress` field at 29 literals.

`tests/js/rail.js` is 446: the auto-hidden rail's slide checks (dwell token, durations, curve, reduced-motion gate,
the x and visible bindings, the build-once Loader) join the Mounts and cursor-follow checks already there.
`ui/Pane.qml` is 1182: `railRevealed` and `railX` pass the sliding rail's state to `railState` in `ui/Ipc.qml`.

`src/vulkan.rs` is 0.3.2's own exception, recorded rather than split. PR119's display-GPU pin took
it from 472 to 604 lines, the growth being `icd_for_displays`, `display_pin` and the tests that
drive a hybrid tree this box cannot produce. The file has one subject, which is what Vulkan can be
asked for on this machine, and splitting the fake-tree tests away from the function they pin would
make the seam the test harness rather than the subject.

`src/backend/thumbworker.rs` is 0.3.2's second recorded exception, at 855 lines: 498 before its
`#[cfg(test)]` line and 357 from it. The file is one job's confinement, the descriptor hand-off, the
limits, Landlock, the seccomp call filter and the reap, and its walk test checks the filter's tables
against `asm/unistd_64.h` and `linux/sched.h` beside the tables themselves. The same release moved
three recorded ceilings: `src/backend/thumbs.rs` 432 to 441 for routing a video to the worker,
`ui/Row.qml` 410 to 421 for the row diet's `Loader`s, and `ui/Ipc.qml` 762 to 780 for the three
readers of a dual pane's path and the file row height a density sets. Each count is `wc -l` on the file at the commit that recorded it.

0.3.3 records its growth the same way, each count re-derived with `wc -l` at the commit that
recorded it. `src/backend/thumbworker.rs` 855 to 903 for the aarch64 tables of #187, whose test still
checks each against the kernel header, then to 953 at v0.3.3 itself for the checks against the numbers older
headers carry, recorded in 0.3.4 once the gate showed it had been failing since the tag. 0.3.9 takes it 953 to 962 for the `av_cpu_force_count(1)` wiring, because one libav thread per video costs less CPU for the same PNG bytes. `src/vulkan.rs` 604 to 620 for the skip on a build box with no
Vulkan loader. `src/backend/localsend.rs` crosses the cap at 403, from 399, for its test's tolerance of
a descriptor `sleep` closes just after exec; the file is the LocalSend bridge and its tests, one
subject. `src/tui/actions.rs` 999 to 1016 and `src/tui/model.rs` 1174 to 1196 for the anchored re-sort
and the cursor keys that spend it.
`ui/PickerWindow.qml` 632 to 676 for the chooser's sort header, PR #185, which yields to the save form, then to 706
for the file double-click send (w9 `doubleActivate`, the mark-then-accept reaching Enter's own accept). `ui/ChromeBar.qml` 409 to 421
for the handlers that stop under Quick Look. `ui/Sidebar.qml` 532 to 543 and `ui/NetworkMounts.qml` 553
to 560 for the rail's one-step settle. `ui/OpenWithDialog.qml` 583 to 588 and `ui/Ipc.qml` 780 to 781
for the scrollbars of PR #128, and `ui/WindowBody.qml` 476 to 484 for the dual view's launch folder.
`src/backend/run.rs` goes from 429 to 441, 9 lines for the anchored re-sort's reply and 3 for U7's prefetch
record at the first rows reply, then to 442 for U9's `collisions` request, and U7 takes
`ui/js/Keymap.js` from 310 to 313 for the generator's
first-use hint build. `ui/Pane.qml` goes from
640 to 641 for the dual path strip's `inputLive`, the chrome's Quick Look gate on the pane's own crumbs,
and to 645 for U9's `CollideHost`, the collision card every paste, drop and menu transfer asks through,
then to 647 for "The listing swap"'s `swap` alias and its comment. That section takes `ui/Ipc.qml` two lines
further, to 791, for its `swapState` reader, and `src/backend/run.rs` from 442 to 449 for the stale-rows
refusal ahead of the dispatch, the numbering's first value and its move in `forget_rows`; the refusal itself
and its tests are `src/backend/rowguard.rs`. It moved the listing's `listed` and `rows` handling out of
`ui/PaneWire.qml` whole into `ui/PaneSwap.qml`, inside the soft budget, which took `ui/PaneWire.qml` from 485
to 453, under its recorded ceiling.
Its review then moved the list arm's success tail into `run::adopt_listed`, which the `list_dir`
writability test drives, and the
backend's start into `State::new` and `Tables::load`, which took `src/backend/run.rs` back down to 427, now
its recorded ceiling.
`src/uistate.rs` goes from 440 to 442 for `Rule::Version`, one arm in `fits` and the refusal in `check`
with its comment, less one stray blank line in its tests; the `showUnmounted` migration itself went to
its own module, `src/uimigrate.rs`, 174 lines inside the soft budget with its `#[cfg(test)]` at 41, so
40 lines of implementation and 134 of tests, rather than raising that ceiling further.
`ui/Ipc.qml` goes from 781 to 789 for U9's `collideState`, the card's reader for `tests/ui.sh collide`.
`src/backend/opsdispatch.rs` stays at its recorded 536, because the menu selection lookup moved into
the new `src/backend/collide.rs` with the rest of the collision logic.

The updater made room rather than raising a ceiling. `ui/js/Settings.js` is 407 of its recorded 427:
the About section's rows moved whole to `ui/js/SettingsAbout.js`, and Update Flea's Menus switch took two
lines back. `ui/js/Menu.js`, which stood at the 300 line hard cap, is 287: `refreshedCursor` moved whole to
`ui/js/MenuRefresh.js`, 23 lines with its one caller in `ui/ContextMenu.qml`, and the Update Flea row took
seven lines back. `ui/ContextMenu.qml` is 524 of its recorded 534, because its two scroll-edge fades became
`ui/MenuEdgeFade.qml`, and `ui/SettingsPanel.qml` is 541 of 542, because the About rows now carry their
own URLs. `ui/SettingsRow.qml` 408 to 409 and `ui/WindowBody.qml` 483 to 484 stay inside their recorded
ceilings. Make Flea the default put its processes in the new `ui/DefaultClaim.qml` (134 lines, 73
before its reads were numbered, each answer joined from exit and text, and a program that never
starts caught) and its state in `ui/js/MakeDefault.js` (174, from 139), and took `ui/AboutFacts.qml`'s
handler query with it (110 to 103). `tests/js/settingsabout.js` went from 187 to 250 lines for the same review, over the 200 line
soft budget and not the hard cap. The row spends the last line of `ui/SettingsPanel.qml`'s ceiling on its route, 542 of 542, and
raises `ui/SettingsRow.qml`'s from 409 to 410 for the note that elides on one line instead of wrapping. `src/update.rs` is 301 lines with its tests in `src/update_tests.rs`, over the soft budget and
not the hard cap; the seam if it needs one is the six parsers of what each command printed.

Movebatch moves one ceiling, re-derived with `wc -l`: `src/backend/opsreq.rs` 402
to 467 for driving cross-device moves through the batch (full, folder-change, cancel, failure
and end closes); the batch itself is the new `src/backend/movebatch.rs` at 349 with its tests
in `src/backend/movebatch_tests.rs` at 279, both over the soft budget and inside the hard cap,
and `src/backend/durable.rs` stands at 364 with the batch's one-confirm union flush.

Durable copies record two ceilings, each re-derived with `wc -l` on the integrated 0.3.6 branch.
`src/backend/copyfile.rs` 404 for the per-file sync a removable or network destination takes, and
`src/backend/opsreq.rs` 402 for carrying the batch's durability context and its verdict on the
done line; the policy itself is all `src/backend/durable.rs`.

Fix3-durable2 moves three ceilings, each re-derived with `wc -l`: `src/backend/copyfile.rs` 432
to 434 for the cancelled-tree forget, `src/backend/renamecompat.rs` 390 to 416 for the
flush-failure take-back and its test, and `src/backend/durable_tests.rs` 323 to 520 (beside the dest-only confirm test) for the
cancel, empty-finish, file-fail, drive-name and parent-classify tests; `src/backend/durable.rs`
stands at 297 inside the hard cap for the mount-named drive, the landed count and the full-word
rename.

Durability's UI half records one ceiling, re-derived with `wc -l` at the commit that recorded it.
`ui/StatusBar.qml` 397 to 446 for the clickable "z undoes" (the undo segment beside the rest the
secondary already drew, its hover lift, the click that reaches the strip's own pane through the
same `Ops.undo` the z key takes, and the `hintRestMetrics` that keeps the reservation exact) and
for the final-flush Esc guard. The card's own flush state lives in `ui/js/Transfer.js` 94 to 121
and `ui/TransferCard.qml` 271 to 276, both inside their budgets; `ui/js/Ops.js` keeps its recorded
367 by extending two object literals in place, `ui/PaneWire.qml` stays inside its recorded 485 at
453, `ui/Backend.qml` at 400 is exactly at the hard cap, and `ui/Ipc.qml` goes from its recorded 792
to 793 for the undo target's own `textState` in the footer JSON (the hover-lift read),
beside the transfer-card headline, writing flag and undo control state that one extended line
already carries.

Fix-status takes `ui/StatusBar.qml` from its recorded 446 to 451, re-derived with `wc -l`:
the busy mark moves behind a `Loader` active on busy and sizes from `Theme.chromeMarkSize`
with every centre child vertically centred, the undo texts stay empty unless split, the
secondary lane moves ahead of the undo target so esc keeps the 0.3.5 order ahead of z,
`hintWidth` returns to `hintMetrics.width`, and `clickUndo` passes the rename, search
typing and selection band gates the z key passes.

F037qml moves three ceilings, each re-derived with `wc -l`: `ui/StatusBar.qml` 451
to 457 for honouring every centre role instead of collapsing to foreground,
`ui/TrashView.qml` 474 to 476 for the named press scale, and `ui/Theme.qml` 405 to
415 for the body-face advance and the clamped stored column widths. Later work leaves
`ui/StatusBar.qml` at 456 and `ui/TrashView.qml` at 475, each re-derived with `wc -l`.

Integrated on the 0.3.6 branch after #194, the hidden-rail eject takes `ui/WindowBody.qml` from 497 to 507, re-derived
with `wc -l` on the integrated branch.


0.3.6's folder jump records three ceilings, each re-derived with `wc -l` at the commit that recorded
it. `ui/ChromeBar.qml` 421 to 438 for the jump's request signal and alias, the strip's rise over the
listing while the dropdown shows, the field's `Keys.forwardTo` and the `PathJump` it owns with its decline back to the typed path, and to 439 for the
dropdown padding's dismiss into `closeEdit`; the dropdown,
its sources and its keys are all `ui/PathJump.qml`. `ui/WindowBody.qml` 484 to 486 for carrying the
request to the pane's backend and its answer back, the two lines Tab's peek already spends.
`src/backend/run.rs` 427 to 428 for the `jump` arm, whose work is all `src/backend/jump.rs`. Fix4-lazyjump
takes `ui/ChromeBar.qml` from its recorded 439 to 468 for the lazy jump Loader with its three live bindings
and its signal connections, and `ui/WindowBody.qml` from its recorded 557 to 558 for the null guard that
drops a jumped answer arriving before the bar ever opened, each re-derived with `wc -l`.

Trashone takes `ui/js/Ops.js` from 335 to 367 for the five singular/plural sentence helpers every
delete confirm and status line now shares, `ui/TrashView.qml` from 466 to 467 for the one import
that reaches them, `src/tui/render.rs` from 822 to 835 for the singular TUI confirm and its test,
and `src/tui/model.rs` from 1196 to 1197 for the noun on its Deleted line.

Fix3-rest takes `src/tui/render.rs` from its recorded 835 to 889 for the shared one-vs-many
helpers (`word`, `items`, `marked`, `hidden_note`) with their tests, and `src/tui/model.rs` from its
recorded 1197 to 1247 for the singular-aware clipboard, search, trash, transfer and bulk lines
with their one-and-many tests plus the echo-wire helper in `src/tui/wire.rs`, each count
re-derived with `wc -l`.

ExtThumbs moves seven recorded ceilings, each re-derived with `wc -l`: `src/backend/run.rs` 428
to 429 for the fsinfo class beside the figures and the thumb flag; `ui/Pane.qml` 673 to 687 for
the storage class, its menu binding and the class toggle; `ui/ContextMenu.qml` 566 to 570 for the
class property and the two fields the row reads; `ui/PreviewColumn.qml` 480 to 489 for the manual
hold, its note and the text cap; `ui/Preview.qml` 417 to 420 for the Quick Look text cap;
`ui/js/Focus.js` 334 to 336 for the class row's dispatch; `ui/Ipc.qml` 791 to 794 for the class
and hold readers. The row's own decisions went to the new `ui/js/ExtThumbs.js`, 69 lines inside
both budgets, rather than into `ui/js/Menu.js`, which takes the inventory line and one call and
stands at 297 with 3 lines under the hard cap; `ui/js/Settings.js` takes the three checks, the
hint and the renamed cell at 419 of its recorded 427.

Fixext moves three recorded ceilings, each re-derived with `wc -l`: `ui/Pane.qml` 705
to 717 for the storageKnown gate, the ExtThumbs refresh and the preview change hook;
`ui/PreviewColumn.qml` 495 to 499 for the manualHold terms on text, PDF and the original
fallback plus the truncate flag; `ui/Preview.qml` 456 to 457 for the Quick Look truncate
flag. Inside their budgets: `ui/js/ExtThumbs.js` at 91, `ui/PreviewLines.qml` at 99,
`ui/PreviewText.qml` at 83, `ui/SelectionPreview.qml` at 251, `ui/ColumnsArea.qml` at 326,
`ui/js/Nav.js` at 251, `ui/PaneWire.qml` at 479 of its recorded 485, `ui/js/Settings.js`
at 420 of its recorded 427.

The Locked tile's own menu raises two recorded ceilings rather than splitting a third file.
`ui/ContextMenu.qml` goes from its recorded 534 to 566 for the tile entrance (`tileTarget` and
`tileMode`, `openLocked`, the `openBackground` route, the `buildEntries` arm and the
provider-refresh guard), and `ui/Pane.qml` from its recorded 648 to 673 for the tile target, the
menu bindings, the locked dispatch and the m key's locked arm. The rows themselves went to the new
`ui/js/LockedMenu.js`, 43 lines inside both budgets, rather than into `ui/js/Menu.js`, which stands
at 292 with 8 lines under the hard cap; `ui/js/Nav.js` takes `lockedTarget` and stays at 248,
inside the soft budget. `tests/js/nav.js` holds its new locked cases at 299, one line under the hard
 cap and not over it. Each count re-derived with `wc -l` at the commit that recorded it.

Eject with a hidden rail raises three recorded ceilings rather than keeping a poller alive.
`ui/Pane.qml` goes from its recorded 673 to 676 for the `ejectHidden` route into the rail,
`ui/WindowBody.qml` from its recorded 487 to 497 for the mid-dialog rail-hide guards on the
network save and the share-browser mount, and `tests/js/focus.js` from its recorded 374 to 403
for the hidden-rail release, completion and not-inside cases. `ui/PaneRail.qml` holds the
transient one-shot host at 152, inside the soft budget, and `ui/js/Eject.js` stays at 153,
inside its own. Each count re-derived with `wc -l` at the commit that recorded it.

Trashflake takes `src/backend/trashdelete.rs` from its recorded 895 to 901 for `remove_tree`'s
arrival gate, which checks child counts through `matches()` because a same-tick arrival keeps a
directory's size and mtime, plus the thread-local walk counter that proves one delete runs exactly
one `matches()` walk. Count re-derived with `wc -l`.

The GVFS bridge raises two recorded ceilings rather than splitting a third file.
`ui/NetworkMounts.qml` goes from its recorded 560 to 578 for the bridge hold (the `sticky`
signal, the `GvfsBridge` service with its four handlers, and the info leg opening through
`bridge.ensure` instead of at once), and `ui/Sidebar.qml` from its recorded 543 to 545 for
the one `onSticky` line that hands the wait's line to the pane that asked. The decisions
went to the new `ui/js/GvfsBridge.js`, 177 lines inside the soft budget, and the processes
and timers to the new `ui/GvfsBridge.qml`, 122 lines inside it; `ui/StatusBar.qml` takes the
busy mark and stays at 397, inside its 400 hard cap. Each count re-derived with `wc -l` at
the commit that recorded it.

The #323 hotfix takes `ui/WindowBody.qml` from its recorded 816 to 817 for the `clearSurface` flag `ui/boot/shell.qml` reads, re-derived with `wc -l`.

Issue 194 takes `ui/NetworkMounts.qml` from its recorded 560 to 656 for the smb FUSE guard and the repair that peeks gio's folder, then opens the matching entry out of the FUSE root through backend.peek instead of reading a wrong mount as an unreadable directory, and `ui/WindowBody.qml` from its recorded 487 to 497 for routing a typed network address to the rail's own open-a-share path instead of a local listing. The matching lives in `ui/js/Protocols.js`, 202 to 296, and the bar's hand-back in `ui/js/PathBar.js`, 204 to 214, both over the soft budget and under the hard cap. Each count re-derived with `wc -l`.

RailEject and CloudMounts raise five recorded ceilings rather than splitting a sixth file.
`ui/NetworkMounts.qml` goes from its recorded 703 to 727 for the cloud FileView on
`/proc/self/mountinfo`, the FUSE rows it merges after Dropbox, and the cloud activation that
opens the mountpoint directly; `ui/Sidebar.qml` from its recorded 553 to 569 for `ejectRow`
and its two repeater wirings; `ui/js/Ops.js` from its recorded 367 to 371 for the verdict
note on the done line; `tests/js/ops.js` from its recorded 384 to 390 for that sentence's
four checks; and `tests/js/status.js` crosses the hard cap at 304 for the secondary-lane
checks, recorded rather than split. The mark predicate went to `ui/js/Eject.js`, 153 to 179,
the cloud table to the new `ui/js/Cloud.js`, 67 lines inside both budgets, the hint split to
`ui/js/Status.js`, 188 to 199, and the rclone verdict to `src/backend/durable.rs`, 223 to 249,
each inside its budget. Each count re-derived with `wc -l`.

The GVFS bridge review moves four recorded ceilings, each re-derived with `wc -l`: `ui/NetworkMounts.qml`
727 to 768 for the repair waiting on the bridge before its first peek, the file-or-folder ready that
routes a typed file URL to the opener instead of listing it, the repair-wait in the single-flight
guard and cancel, and the `openFileRequested` signal; `ui/WindowBody.qml` 507 to 535 for the lazy
window-long network host Loader, the typed address opening through it instead of the rail, the dialog
mounting and landing through it so a rail unload mid-mount loses no answer, and the share browser
activating through it; `ui/Pane.qml` 717 to 730 for the injected network service, its first-need
builder and the dropbox service reading the host rather than the rail; `ui/Ipc.qml` 796 to 801 for the
result reader preferring the host while the rail is hidden. `ui/GvfsBridge.qml` 122 to 157 for the
detached start, the whole-ensure deadline with its consume-once flag and the check-file-classify ops,
`ui/Sidebar.qml` falling 569 to 562 inside its recorded ceiling for the injected service, and
`ui/js/GvfsBridge.js` 177 to 198 inside its 200 soft budget for the timeout, the file-aware checks
and the classify.

`src/backend/ops.rs` split to `src/backend/renamecompat.rs` at 455: composing PR 35's safe rclone
rename into the release tree put the rename exception over the 400-line hard cap, so the exception
and its tests moved to the module that already owned classifying which rename failures need it.
Both sides re-derived with `wc -l` on the files after that split and its review rounds:
`src/backend/ops.rs` was 305 and `src/backend/renamecompat.rs` was 382, so both were under the 400
hard cap and both over the 250 soft budget, which `tools/flea-file-budget` warns about and does not
fail on. `src/backend/ops.rs` later crossed the hard cap and is recorded in `tools/flea-file-budget` at 444.

`src/backend/renamecompat.rs` split to `src/backend/mountinfo.rs` at 396: a review round needed one
more test and the file had four lines left under the hard cap, so `mount_type_in`, the two helpers
that decode its octal escapes, and the three tests over them moved out. The seam is the parser's own
subject, which is the filesystem type of the mount that owns a path, decided from a body of text it
is handed and from nothing about renames; the one line that reads `/proc/self/mountinfo` stays with
the caller that needs it. Re-derived with `wc -l` after the move and the test it made room for:
`src/backend/renamecompat.rs` was 325 and `src/backend/mountinfo.rs` 97; later rounds pinned five of
its tests to the arm each names and took the rename module to 346, so the parser is under both
budgets and the rename module is under the hard cap and over the soft one.

`ui/PreviewColumn.qml` is at 477: the Columns sharp stage (a second `Image` decoding the original at the
frame size over the cache file) was removed before 0.3.5 shipped, because it cost 0.4 to 0.6 s of CPU a
visit on a 33 Mpx PNG and 2 to 4 MB of PSS over v0.3.4. As in v0.3.4 the frame draws the row's 256 px
cache file, and decodes the original only when no cache file exists, now at the exact fit of the frame and
EXIF-upright; a cache file is never enlarged past the original's own size. The sharp frame returns in
0.3.6 from a disk-cached sharp file, by design. `tests/preview-decode.sh` pins it from outside the
column: a key-repeat sweep opens only the first moved row's cache file t0.png, no more often than one load opens a cache file, and no original, and a rest opens the cache file
and no original. It also pins Quick Look's `ui/PreviewImage.qml`: a 3000x100 banner decodes at the exact
fit (754x25, not the covering 14130x471), and an EXIF-turned photo decodes upright and draws at the exact
fit, decoded whole when its stored size fits the box before the turn, because Qt weighs `sourceSize`
against the stored orientation.

The counts unit groups every row, item, file and match count in thousands and moves three
recorded ceilings, each re-derived with `wc -l`: `ui/js/Ops.js` 331 to 335 for the `Format.js`
import and the `deletedLine` helper that took `ui/PaneMenuActions.qml`'s delete verdict (which
falls 404 to 402, inside its recorded ceiling), `shelf/Model.js` 655 to 669 for the shelf's own
`grouped` thousands separator, which `shelf/Run.js` imports rather than reaching up to
`ui/js/Format.js`, and `src/tui/render.rs` 807 to 822 for the TUI's `grouped` beside `bytes`
with its three vectors. `src/tui/model.rs` holds every call site and stays at its recorded 1196.

Fix2-net moves two recorded ceilings, each re-derived with `wc -l`: `ui/NetworkMounts.qml`
768 to 802 for the peek-first #194 repair with its one bridge start, the rail-count poll
gate and the own-waiter cancel; `ui/WindowBody.qml` 535 to 556 for the single
origin router that replaces the per-rail duplicate handling and the dialog's corrected save and
cancel names. The Photos-driven `ui/Pane.qml` 730 to 734 growth it also carried left with that
feature. `ui/Sidebar.qml` falls 562 to 557
inside its recorded ceiling for the dropped wrappers and the loaded-only bookmark push;
`ui/PaneRail.qml` falls 174 to 161 inside both budgets for the removed duplicate router.

`ui/PreviewColumn.qml` is at 505: the sharp settle, the mtime-keyed cache identity and the
three decode counters `tests/sharp-decode.sh` read were reverted under review, and the replacement
sharp test pins the product path from outside the column instead of from inside it. The office
thumbnail's own "no preview" gate (Unsupported shows the mark only when no thumbnail is drawn)
took it from 504 to 505.

**Every count in this section is a SNAPSHOT, not a live figure, and eleven of the eighteen had
drifted by 2026-09-01: `src/heap.rs` was claimed at 15 and is 100, `ui/Row.qml` at 166 and is 310,
`ui/Theme.qml` at 264 and is 187.** Nothing was over the hard cap when that was checked; only the
record was wrong. So read the numbers below as the reasoning's own context, never as the current
size of anything, and run `tools/flea-file-budget` for what a file measures today. The warning
directly above this paragraph was already there and was violated eleven times in the paragraphs
beneath it, which is why this one states the failure rather than repeating the instruction.

`src/backend/proto.rs` was 241 lines when this was written, under both budgets: 71 are the wire types,
the request dispatch and the four one-line responses, the other 170 the test module. It has
been split twice, each time at the seam that leaves each file a single job. **At 399 of the
400 hard cap** `src/json.rs` took the whole of what this tree's JSON then was, the field scanner as
well as the escaper: the scanner is protocol-agnostic by construction, the decoding half of the
encoder already living there, and the same mutations still redden the four tests that moved
with it. **That is no longer the whole of this tree's JSON**: the state file needed a whole-document
type, so `src/jsondoc.rs` was written beside it and `json.rs` kept the one-line wire scanner alone,
which is what its own header comment and the module map at "Module map" both now say. **At 489,
after the dirsize and Kind wave pushed it through the cap**, the rows
serialiser moved out to `src/backend/rows.rs`: every other response is one `format!` line,
and the one that loops, allocates and owns the Kind dictionary was the file's whole growth.
The old rule that every consumer imports the wire layer from `proto` alone went with it:
`run.rs` and `prewarm.rs` now import `rows_line` from `rows` and everything else from
`proto`, the same shape as the `thumbspec`/`thumbargv` split. Ten serialiser tests and the
literal-database `dbs()` helper moved with `rows_line` unchanged; the request and one-line
response tests stayed.

`src/backend/rows.rs` is 175 lines by `wc -l`, under the soft budget: `rows_line`, its Kind dictionary and the
execute-bit mount decision. Its serialiser tests live in `src/backend/rows_tests.rs` (255 lines) and its mount tests in
`src/backend/rows_mount_tests.rs`, sibling files the module names with `#[path]`, since the two merged row fields took
the file past the 400-line hard cap with its tests inline. It is
one job: serialise one window of rows, with the per-response dictionary that sends each
distinct Kind string once and an integer per row. `kind_for` lives here because the
dictionary is its only caller.

`src/heap.rs` is 15 lines by `wc -l`, well inside both budgets: two named constants, one
`extern "C"` declaration and one call, in the same shape as `src/thp.rs`.

`src/json.rs` is 187 lines, under both budgets. 101 are the scanner and the escaper and 86
are the test module. It is one job in two directions: pull one
named field out of one JSON line, and escape one string into one. Nothing here builds or
validates a document, because the wire is one object per line and never anything else.

`src/jsondoc.rs` is 379 lines by `wc -l`, over the soft budget and 21 under the hard cap, with its
`#[cfg(test)]` at 273, so 272 lines of implementation and 107 of tests. **Those three read 352, 272
and 271 until this round and all three were one out**: `wc -l` on the commit that wrote them said
353, the fourth count on this branch read off the shape of an edit rather than off the artefact.
It is one job in two
directions, the same shape as `json.rs`: a whole JSON document in, and the same document back out
with its own numbers written the way they were read. **It stood at 398**, and this register said the
next change here would split `parse` off from the `Json` type plus `render`. That is not the cut
that was taken. `jsondoc::parse` is called from 20 sites in four other modules, two of which
(`uistore.rs` and `uistate.rs`) are themselves over the soft budget, so that split renames 20 lines
in four files and buys a reader nothing. **That count read 17 until this round**, and it was counted
off the shape of the source rather than off `grep -o` over `src/`, which is the fourth count on this
branch to be wrong that way. The string decoder went instead, to `src/jsonstring.rs`: a
different job on the same bytes, with exactly one caller in this file. `parse` against `render` is
still the cut if this file needs another one.

`src/jsonstring.rs` is 113 lines by `wc -l`, inside both budgets, with its `#[cfg(test)]` at 92, so
91 lines of implementation and 22 of tests. It is one job: one JSON string in and one Rust `String`
out, the `\u` escapes and UTF-16's surrogate pairing, which is the reading half of what `json.rs`'s
`escape` writes. It came out of `jsondoc.rs` when `parse_number` needed JSON's own number grammar
and that file had two lines of headroom left; `parse_value` is its only caller.

`src/uischema.rs` is 237 lines by `wc -l`, inside the soft budget, with its `#[cfg(test)]` at 117,
so 116 lines of implementation and 121 of tests. It is one job: the shipped `ui.json` shape and the
rule table beside it. Its tests are half the file because each one is a table read back, and the
rule-edge test lives here rather than in `uistate.rs` because the rules it bites are declared here
and that file has 37 lines of headroom left. **It stood at 250, exactly at the soft budget**, and
the five keys that came out are the round's own subject: `display.opacity`, `display.hyprlandIcons`
and `display.shadows`, which are the compositor's and which Flea mirrors rather than owning a second
writable copy of, and `language` and `updates`, which nothing in this release reads.

`src/uistore.rs` is 397 lines by `wc -l`, over the soft budget and 3 under the hard cap, with its
`#[cfg(test)]` at 195, so 194 lines of implementation and 203 of tests. Just over half the file is
that test module because every claim it makes is about a real file, a real symlink, a real lock and
a real rename, and each of those costs a fixture on disk. The seam for the next change is the four
write helpers at the bottom, `make_dir`, `take_lock`, `refuse_a_bad_target` and `write_new`, which
know nothing about `Store` beyond the paths they are handed.

`src/uistate.rs` is 363 lines by `wc -l`, over the soft budget and 37 under the hard cap, with its
`#[cfg(test)]` at 188, so 187 lines of implementation and 176 of tests. It is one job in three
shapes and all three are the same merge: a file onto the shipped defaults, one caller patch onto a
document, and 0.1.3's `view.json` onto the defaults. They share `merge`, `fits` and the `SCHEMA`
walk, so cutting `patched` away from `from_file` would put the validator on one side of a file
boundary and the rule table's only other reader on the other. The seam, if this ever needs one, is
the value predicates at the bottom, `one_line`, `unique_keys`, `is_action_id` and `is_a_place`,
which know nothing about a document or a schema.

`src/backend/thumbspec.rs` is 312 lines, over the soft budget and under the hard cap: 190 the
discovery, the desktop-entry parser and `is_runnable`, the other 122 the test module. Those
three are one security boundary and are read together, so they stay in one file: splitting the
validation from the exec line it validates would be the wrong cut. **`argv` moved out**, to
`src/backend/thumbargv.rs`, when this file reached 398 of the 400 hard cap. That is a different
job: the table answers "which validated program declares this type", and `argv` answers "what
exact argv does that program get for this input". `argv` reads `Spec.exec` and nothing else here,
and the seam is where the two-URI rule lives, which is easier to see in a file that holds only
the substitution. Every test in the table file builds its fixture through the one-line
`one(body)` helper rather than repeating a seven-line `from_entries` call.

`src/backend/thumbargv.rs` is 121 lines, well inside both budgets: 24 the substitution, 97 the
test module. **That ratio is four to one and it is right**, not a smell: this file is a security
boundary, and every placeholder, the refusal, the absolutisation and both spellings of the input
need a real file, a real symlink and a real directory on disk before they prove anything. A
reader arriving without that context will read the ratio as top heavy; it is the cost of testing
a boundary against the filesystem rather than against a mock.

`src/backend/child.rs` is 231 lines by `wc -l`, inside both budgets and so not one of the files the
tool warns about, with its `#[cfg(test)]` at line 96, so 95 lines of implementation and 136 of
tests. It runs one argv
under a deadline and reports `Ran::Succeeded`, `Ran::Failed`, `Ran::TimedOut` or `Ran::NotStarted`. It came out of
`thumbs.rs` at 397 of the 400 hard cap, and it completes a three-part story each of whose parts is one file:
`thumbargv` builds the inner argv, `sandbox` wraps it, `child` runs the result. Nothing in it
knows about thumbnails, which is why the pool's `JOB_TIMEOUT` stays in `thumbs.rs` and is passed
in.

`ui/Pane.qml` is 393 lines by `wc -l`, over the soft budget and 7 lines under the hard cap. It stood at
exactly 400 of 400 and could not gain a line, which is why `ui/Header.qml` came out of it
first and alone, before any behaviour was added; it then took on the settle timer, the
thumbnail row map, the opener wiring, the input-to-rows stamps and the first-screen settle, and
reached 398. **There was almost no room left**, and PR 34's three-line `openTerminal` would have
put it at 401, so `openCursorMenu`'s body was the helper that went: it is menu placement, and
`ui/js/Menu.js` already owned where a frame sits when it opens at a point. It stays one
component because the integer model, held window, list-reply pairing, focus and action
dispatch share one state owner; splitting them would add a state boundary in the exact
path that prevents untagged backend replies from crossing directory navigation.

`ui/Header.qml` is 70 lines, well inside both budgets. It is the column header band, its
labels and its rule, lifted out of `Pane.qml` whole and carrying no behaviour of its own. The
cut shipped as its own commit exactly so that no behaviour change could hide inside a move.

`ui/js/Errors.js` is the second such cut, made for the same reason and shipped the same way.
`Pane.sentence` was already a pure function of two strings with no QML in it, so it moved to
`ui/js/` whole and gained the suite every other file there has, `tests/js/errors.js`, which is
what makes the move provable rather than merely asserted.

`ui/NetworkMounts.qml` is 265 lines by `wc -l`, and it is the third cut of that class. It was 343 on
its own branch and 400 on the 0.1.4 composition branch, over the same base: the two changes are
additive to different halves of one file, so no resolution of that merge fitted the 400 cap, which is
a number no branch gate can see because neither branch is over it alone. Two whole subjects came out
before the merge rather than inside it, which took it to 250, exactly the soft budget; the `gio info`
deadline below then took it to 265, so the file reports over soft again and has 135 lines left before
the cap. `ui/MountListing.qml` is 84 lines and owns the five second `gio mount -l`
poll, its 10 s bound, the re-read queued mid-listing and the collector fallback; the Service keeps one
`_mountListing` string and rebuilds on its `listed()` signal. `ui/NetworkPlaces.qml` is 74 lines and
owns the bookmarks file: the write `FileView`, `rename()`, `forget()`, and the one blocking `write()`
those two share. Both cuts shipped as one commit carrying no behaviour change, the way `ui/Header.qml`
did; what `forget()` writes changed in the commit after it. Neither could go into `ui/js/Mounts.js` or
`tests/js/mounts.js`: `rowMenu()`, `railLabel()` and `removeBookmark()` are what took the first to 299
of its 300 hard cap, the second is exactly 300, and the file that owns the subject was already full.

`ui/Row.qml` is 166 lines, under both budgets. It gained the icon `Image` and its
`sourceSize`, the two read-only aliases the icon checks assert through, and `iconSource`,
which answers a thumbnail URL when the pane holds one for this row and the OEM two-step icon
lookup otherwise.

`ui/Opener.qml` is 92 lines, well inside both budgets: three `Process` objects, three functions
(`open`, `openTerminal` and `copyText`) and five signals. `flea --open` waits for `gio open` and
not for the application, which is 11 to 15 ms against an `Exec=` handler but 0.32 to 0.75 s against
a `DBusActivatable` one, so one process serves every open and a second Enter is dropped for that
long and told to try again; this is the only component in the tree that runs `flea --open` or
`flea --terminal`.

`ui/js/Thumbs.js` is 77 lines by `wc -l` against a 200-line soft budget, and its suite
`tests/js/thumbs.js` is 66. It is arithmetic over the row map and nothing else, with no QML
import, which is what lets `./tests/js.sh` mutate it and watch a check redden.

`src/backend/thumbwrite.rs` is 280 lines, over the soft budget and well under the hard cap: 179
the temp creation, the chunk writing and the marker, the other 101 the test module. It went over
the soft budget when `write_stamped` gained the strip pass that keeps a published entry to one of
each key it owns, and the test that pins it walks the chunks twice, once first-match and once
last-match, because agreeing is the whole property.

`src/backend/thumbcache.rs` is 312 lines, over the soft budget and well under the hard
cap. 176 of those are the test module, which carries its own on-disk fixtures: `lookup`'s
ordering and its `Thumb::MTime` guard are both invisible to a pure-function test, so they
are proved against real files written under a per-pid temp root through `Cache::at`. The
implementation stays one file because the URI builder, the digest-named paths and the
`tEXt` reader are three parts of one cache key: a change to any one of them silently stops
matching entries the rest of the desktop wrote, and the tests that pin that against a real
entry have to see all three.

`src/backend/run.rs` is 425 lines by `wc -l`, already over the hard cap before this change, and has
no test module at all: it is the command loop and the window writes, and every
one of its behaviours is proved through the real binary by `tests/protocol.sh` and
`tests/thumbs.sh`. The two small structs it carries, `Tables` for the four databases read
once per process and `State` for everything the loop mutates, exist so a handler takes six
arguments instead of the twelve the flat form reached; their fields are `pub(crate)` because
the thumbnail request policy in `src/backend/thumbreq.rs` is the same loop's other half. **It
reached 451 of the 400 hard cap in the dirsize wave and was split there**: this file already
described it as "the command loop and the thumbnail request policy", two jobs, and the cut is
that sentence.

`src/backend/thumbreq.rs` is 133 lines by `wc -l`, inside both budgets and, like `run.rs`,
without a test module: `tests/protocol.sh` and `tests/thumbs.sh` prove it through the real
binary. It is the thumbnail request policy alone, the per-row cache lookup, the queue-once
map, cancel and result reporting, moved out of `run.rs` whole. Nothing in it touches the
event loop, and `run.rs` keeps `forget_rows` because a listing change invalidates dirsize
state too, not only thumbnails.

`src/backend/thumbs.rs` is 393 lines by `wc -l`, over the soft budget and under the hard cap. Its
`#[cfg(test)]` is at line 250, so 144 of those are the test module, and that is where the cost sits: proving cancellation without a
race needs a worker pinned inside a real child, and the round trip through a real thumbnailer,
the real sandbox and the rename is the only test that proves the subsystem end to end. The
implementation is the other 249 lines, after the PNG writing and the temp creation moved out to
`src/backend/thumbwrite.rs` and running one child under a deadline moved out to
`src/backend/child.rs`. What is left is the queue, the worker and one job's lifecycle, and it
stays one file because the queue, the pop and `cancel` share one invariant: splitting the worker
from the queue it pops would put the two halves of that invariant in different files.

0.3.5 takes `ui/WindowBody.qml` from 484 to 485 for the status bar's arm owner, the Trash view while that view
is open and the pane otherwise, so a dd prompt ends the moment its arm does.

`ui/Theme.qml` is 264 lines, over the soft budget and under the hard cap. Theme and
user-override parsing plus palette and token application stay together as the single
theme owner. Splitting its pure parsers is deferred because that change needs its own
automated regression coverage.

The EXIF orientation pass records four ceilings, each re-derived with `wc -l` at the commit that
recorded it. `src/backend/imagesize.rs` 354 to 475 for the `Header` type, the `jpeg_header` walk
that reads the first Exif APP1's head in the same pass, `exif_orientation` and the byte-order test;
it is one job, header bytes in and stored dimensions plus orientation out, so it stays one file.
`src/backend/metareq.rs` 404 to 423 for the `orientation` field, the `header()` call and the
`orient` slot on the line plus its test. `ui/Preview.qml` 391 to 417 for `imageRow`, `imageTurn`,
`askImage()` and the `turn`-before-`path` bind. `ui/PreviewColumn.qml` 478 to 480 for the `turned`
swap on its original fallback; `ui/PreviewImage.qml` stays inside its budget at 98.

The preview swap records three ceiling moves, each re-derived with `wc -l` at the commit that
recorded it. `ui/Preview.qml` 417 to 452 for the swap wrapper round the Quick Look panes, the
`load`/`show` split and `lookReady`; it crosses the 400 hard cap, so the ceiling above is its
recorded exception. `ui/PreviewColumn.qml` 480 to 486 for `pending`, `loadingHeldOff`, `pdfDrawn`
and the fallback's `heldOff`. `ui/Ipc.qml` 791 to 792 for the `previewSwapState` reader. The new
`ui/PreviewSwap.qml` (238), `ui/js/PreviewSwap.js` (72) and `tests/js/previewswap.js` (70) sit inside
their budgets and carry no ceiling.

Quick Look's photo no longer waits for its EXIF turn: `ui/Preview.qml` 452 to 453 for clearing
`imageRow` once the answer lands, the flag that re-asks a meta a listing change swallowed.

The menu unit moves three recorded ceilings, each re-derived with `wc -l`. `ui/ContextMenu.qml`
570 to 578 for the locked carry (`lockedChosen`, read before `close()` the way `railKey` is) and
`ui/Pane.qml` 702 to 705 for its `onLockedChosen` dispatch, which replaces the post-close
`menu.forLocked` read that always answered false. `tests/js/focus.js` 404 to 407 for the
`volumeMenu: true` stick fixture and `ui/js/Eject.js` stands at 171, inside the soft budget, for
`releaseFromRows`, which picks the eject or unmount row by name instead of taking rows[0].
`tests/ui.sh` `case_eject` seeds `showUnmounted` on now, with `menu_seek Eject` and a Mount tail.

Fix2-rail moves two recorded ceilings, each re-derived with `wc -l`. `ui/js/Focus.js` 339 to 366
for `canUndo`, the one predicate the z key and the status bar's click refuse through, and
`tests/js/status.js` 304 to 354 for its checks (the verdict-note undo carry on both notes, the
displayed-Starting busy rule and the shared gate). Inside their budgets: `ui/js/Status.js` at 216,
`ui/StatusBar.qml` at 450 of its recorded 451, `ui/SidebarRow.qml` at 284, `ui/PathJump.qml` at 392,
`ui/JumpPath.qml` at 51, `tests/jump-ui.qml` at 288.

Fix2-preview moves one recorded ceiling, re-derived with `wc -l`: `ui/Pane.qml` 730 to 737
for the ExtThumbs verdict (`extVerdict`, the edge `refreshExtThumbs` spends, and the single
refresh `toggleExtThumbs` keeps through `onPreviewChanged`). `ui/PaneWire.qml` takes the
verdict sync on `fsinfo` and stays at 483 inside its recorded 485; `ui/PreviewColumn.qml`
keeps its recorded 499 with no added line.

Fix2-gvfsparse records one ceiling, re-derived with `wc -l`: `src/backend/gvfslist.rs` 393 to
434 for the always-on `-h`, the spoof-proof target split, the progress-bound gio wait with its
chunk-stamping reader, and the three tests that pin them. `src/backend/meta.rs` falls 388 to
385 inside the soft budget for the one-line `SLOW_PASS_MS` comment; `src/gvfsprefetch.rs` keeps
288 lines with the `raw_output` call shortened in place.

Review round 2 on the gvfs listing moves `src/backend/gvfslist.rs` 434 to 435, re-derived with
`wc -l`, for the assertion that pins the cached mtime of a gio symlink row.

Fix3-pss2 moves one recorded ceiling, re-derived with `wc -l`: `src/backend/gvfslist.rs` 435 to
458 for replacing the per-row owned `meta_cache` map with the compact offset-keyed store (the
10,000-row store-shape test and the two tests its build_listing rewrite touched).
`src/backend/listing.rs` stands at 192 inside the soft budget for the `GioMeta` record, the
symlink side store and the two binary-search lookups; `src/backend/meta.rs` stands at 395 inside
the hard cap for the store lookups and the cached-sort test with its injected-stat seam.

Review round 3 moves `src/backend/copyfile.rs` 428 to 432 and `src/backend/copyfile_tests.rs` 411 to
412, re-derived with `wc -l`, for the unconfirmed EXDEV copy handed to the caller as a partial.

The FUSE move fallback (issue 282) moves two ceilings, each re-derived with `wc -l`: `src/backend/copyfile.rs` 730 to
732 for the `move_any` arm that sends a refused `RENAME_NOREPLACE` to `move_cross_device`, and
`src/backend/copyfile_tests.rs` 607 to 668 for its two cases and their shared tree and forced-fallback helpers.

Fix2-photosmove moves two recorded ceilings, each re-derived with `wc -l`:
`src/backend/copyfile.rs` 404 to 428 for the EXDEV confirm before the remove (`move_cross_device`
with its `confirm_dest`, which flushes the touched folders or the parent when no context is set
and answers `DIR_UNCONFIRMED` keeping the source), and `src/backend/copyfile_tests.rs` new at
411 for the two tests that pin it. `src/backend/redo.rs` falls 329 to 327 for
the single journalled step.

Fsinfoearly moves one recorded ceiling, re-derived with `wc -l`: `src/backend/run.rs` 455 to
470 for the slow-mount hook (the `FsInfo` owner, its `Event::FsInfo` arm, the `list` hook after the
rows and the `fsinfo` answer that never blocks). The worker is the new
`src/backend/fsinforeq.rs` at 319, over the soft budget and inside the hard cap; `src/backend/extclass.rs` stands at 219
with `gvfs_root` and `classify_entry`, and `src/backend/mountinfo.rs` at 142 carries the mount point.

The fsinfo ask gate and the symlink class take `src/backend/fsinforeq.rs` from 319 past the hard
cap to a recorded 406: the `asked` gate and its test, the resolve that follows the raw mount
check with its tests, and the one-statfs reader seam, each count re-derived with `wc -l`;
`src/backend/extclass.rs` stands at 291 with `resolved` and `classify_in`.

Review round 3 on the 0.3.6 fixes moves `src/backend/fsinforeq.rs` 406 to 407 for the assertion that the
worker reports a symlinked share's figures, and records `src/backend/jump_tests.rs` at 403 for the tests that pin the
zoxide keep guard and the reaped slot, and takes `src/backend/meta.rs` from 395 to 399 inside the hard cap for the
sorted-store and device assertions, each re-derived with `wc -l`.

A share's statfs reads the folder's first plain file rather than the folder (docs/protocol.md "fsinfo"), and its
tests move to `src/backend/fsinforeq_tests.rs` at 334, so `src/backend/fsinforeq.rs` falls from 407 to 147 and
leaves the over-cap list; `src/backend/listing.rs` ends at 313 with `first_plain_file` and its test, each count
re-derived with `wc -l`.

Review round 5 and its second run take `src/backend/renamecompat.rs` from 412 lines (recorded 416) to 447 for the
take-back seam and the test that a copy which will not go back answers `rename`, re-derived with `wc -l`.

The rail's network host fixes take `ui/NetworkMounts.qml` 802 to 803 (one arrival poll) and `ui/WindowBody.qml` 556 to 557 (the RailKeys import), each re-derived with `wc -l`.
Sorting moves five recorded ceilings, each re-derived with `wc -l` at the commit that recorded
it. `src/uischema.rs` enters the tool's list at 403 for `hiddenLast`, `rememberSort` and the
`folderSorts` map with its shape, defaults and cap constants. `src/uistate.rs` 442 to 475 for the
`FolderSorts` rule, its place-to-order validation and the oldest-first truncation past 500.
`ui/Backend.qml` 400 to 425 for the folder-order resolution, the remember and forget writers and
the `hiddenLast` both requests carry. `ui/Pane.qml` 702 to 704 for the `hasFolderSort` binding
into the menu and the folder-aware `resetSort`. `ui/ContextMenu.qml` 570 to 572 for the
`hasFolderSort` property the Sort by flyout reads. The map itself went to the new
`ui/js/FolderSorts.js`, 66 lines inside both budgets, rather than into `ui/js/Menu.js`, which
takes the flyout row and one call and stands at 300, exactly at the hard cap; `ui/js/Sort.js`
takes the folder write and the forget branch and stands at 90, and `ui/js/Settings.js` takes
the two Sorting rows at 425 of its recorded 427.

p036lazy moves four ceilings, each re-derived with `wc -l`: `ui/NetworkMounts.qml` 803 to 851 for the
lazy bridge Loader with its `source:` URL, the `ensureBridge` builder, the null-guarded readers and the
asynchronous, change-gated `pollAnswered`; `ui/WindowBody.qml` 557 to 580 for `orderNetworkHost`, its first-rows
trigger and its 2000 ms fallback; `ui/Sidebar.qml` 569 to 576 for the on-demand `networkHost` and the
arrival-pushed bookmarks; `ui/Preview.qml` 457 to 463 for the eager `panes` container, the lazy swap
Loader and its guards. The wrapper itself is the new `ui/QuickLookSwap.qml`, 13 lines inside both
budgets, and `ui/PreviewSwap.qml` stands at 242 inside the soft budget for the `captureSource` seam;
`ui/GvfsBridge.qml` keeps 164 lines with no added line.

r5ui moves two ceilings, each re-derived with `wc -l`: `ui/NetworkMounts.qml` 851 to 867 for
building the bridge before reporting success, the `bridgeMissingReason` and `failBridgeMissing`
helpers with no password retry, and the `Mounts.pollDecision` change gate; `ui/WindowBody.qml`
580 to 585 for the `NETWORK_HOST_AFTER_ROWS_MS` 100 ms timer that orders the host after the
rows paint beside the 2000 ms fallback. `ui/Preview.qml` falls 463 to 461 for the one-line
swap comment and the `Qt.binding` groundInset, and `ui/Sidebar.qml` falls 576 to 572 now that
the rail never builds the host, both inside their recorded ceilings.

f036net moves one recorded ceiling down and deletes two files, each count re-derived with `wc -l`:
`ui/WindowBody.qml` 585 to 551 for building the network host with the window again (`networkHost` a
plain `Flea.NetworkMounts` child, no Loader) and deleting `ui/NetworkHostGate.qml` with its qmldir line,
`tests/lazy-host-live.qml` and the host half of `tests/lazy-objects.sh`; the rail's arrival keeps
working because the host exists before it. `ui/Sidebar.qml` stands at 571 inside its recorded 576 and
`ui/Pane.qml` at 740 inside its recorded 741 for the two comments that no longer promise a lazy build.
`ui/NetworkMounts.qml` keeps 867 lines with its bridge `Connections` rewritten to one handler style,
because Qt connects only one style per Connections object and the mixed block left `onReady` unwired;
`tests/connections-style.sh` sweeps every Connections block under `ui/` for that mix and is wired into
`tests/run-all.sh`.

Railmenus2 records one ceiling, re-derived with `wc -l`: `ui/js/Menu.js` 297 to 335 for the rail
rows living in INVENTORY with kinds R (Mount, Open, Unmount, Eject, Rename, Edit address, Remove
from Network, Remove from Favorites), the rail availability and the hidden-check skip, plus the New
tab and shelf glyph rows. `ui/js/Mounts.js` falls 289 to 250, over the 200 soft budget and under
the 300 hard cap, for the table-driven railMenu/rowMenu; `ui/js/RailMenu.js` stands at 127 inside both budgets for the
INVENTORY favourite row and the generic Open release; `ui/MenuRow.qml` stands at 306 inside the
hard cap for the compact removal; `ui/ContextMenu.qml` stands at 577 inside its recorded 578.

Fixr3r3 records one ceiling, re-derived with `wc -l`: `tests/js/network.js` 300 to 305 for the
volume shape offering both Unmount and Eject and the eject-first release check.

The drop device asks record one ceiling, re-derived with `wc -l`: `tests/js/dropsflow.js` passes the 300-line JS
cap at 301 for the driven columns-area ask and devs-merge checks, rather than a compressed body.

Durprog moves two recorded ceilings, each re-derived with `wc -l`: `src/backend/copyfile.rs` 434 to
459 for the slice confirms (CONFIRM_BYTES with its one-line justification, the sync_file_range loop,
its progress reports and the fallback when a filesystem has no range writeback), and
`src/backend/durable_tests.rs` 520 to 555 for the tests that a durable copy confirms slices while it
writes and that EINVAL from a range flush is not a failed copy; `src/backend/durable.rs` stands at 347
for the sync_range wrapper, its syscall declaration and range_unsupported.

Fixr4r1 moves two recorded ceilings, each re-derived with `wc -l`: `src/backend/copyfile.rs` 459 to
480 for the pipelined writeback (WRITE alone on slice k, then WAIT on k-1 with reports through k-1,
the final fsync confirming the rest, the EINVAL fallback kept on both legs), and
`src/backend/durable_tests.rs` 555 to 638 for driving copy_file_at (EINVAL falls back to final-only
with one fsync and zero waits, a slice failure notes file_failed with one flush and journals the
partial, mids equal waits); `src/backend/durable.rs` stands at 389 for sync_range_write, the
RANGE_WAITS counter and the EINVAL seam. tests/colhero.* are deleted: the real ColumnsArea needs
qs.Commons, Theme/ViewState and Flea children no qml6 harness can load, so any stub rebuild would
re-declare the wiring it claims to prove; tests/ui.sh views is the gate.

Fixr4r2 updates the Fixr4r1 ceilings, each re-derived with `wc -l`: `src/backend/copyfile.rs` stays at
480, the pipelined writeback unchanged (WRITE alone on slice k, then WAIT on k-1 with reports through k-1,
the final fsync confirming the rest); `src/backend/durable.rs` 389 to 421 for the split write and wait seams
(FAIL_RANGE_WRITE plus FAIL_RANGE_WAIT carrying its errno, RANGE_WAITS incremented after a successful wait,
RANGE_LOG in call order, EINVAL and EIO named once); `src/backend/durable_tests.rs` 638 to 724 for the
order-visible proofs (each report records waits completed with mids seeing 1 then 2, wait-leg EINVAL falls back
final-only with zero waits, wait-leg EIO fails with file_failed and the partial, three slices log write 0,
write 1, wait 0, write 2, wait 1, then fsync).
The review fix after it takes `src/backend/durable.rs` to 422 (EIO kept for tests only) and
`src/backend/durable_tests.rs` to 732 (the three-slice stop at the failing wait, the errno kind check).

P036statfs records one ceiling, re-derived with `wc -l`: `src/backend/meta.rs` 399 to
433 for the vfat/exfat serial gate (the gated parallel branch and the slow-pass test that a
slow vfat/exfat pass stays on one thread while slow ext4/cifs still thread).
`src/backend/listing.rs` stands at 214 inside the soft budget for the per-listing `fs_magic`
with its `threaded_for` decision and test; `src/backend/scan.rs` stands at 163 inside the
soft budget for the one statfs per local listing every window reuses.

R5src takes the statfs back out of the listing: `src/backend/scan.rs` 163 to 168 for the
no-statfs test, `src/backend/meta.rs` 433 to 436 for the seeded
slow-pass test, `src/backend/listing.rs` 214 to 250 for the `OnceLock` per-listing answer (one stat
and one mountinfo read at the first slow pass) with its fstype and cache tests, `src/backend/mountinfo.rs` 142 to 168 for the dev-to-fstype lookup,
`src/gui.rs` 382 to 407 for the warm beside gio with its both-jobs test (recorded 407 over the
hard cap, one subject, the launcher), `src/prefetch.rs` 311 to 300 and `src/gvfsprefetch.rs`
306 to 296 for removing the two superseded subcommands, `src/main.rs` 376 to 360 for dropping
their dispatch, and `src/backend/testdir.rs` 264 to 263 for the one-line script comment, each
re-derived with `wc -l`.

P036ramp takes `src/backend/copyfile.rs` 480 to 491 for the doubling slice ramp (FIRST_CONFIRM_BYTES
with its one-line reason, the next_slice_len helper, and the offset-plus-len inflight pair) and
`src/backend/durable_tests.rs` 732 to 766 for the ramped expectations (four mids at 1, 3, 7, 15 MiB,
the ramped wait log, and the first-slice red test), each re-derived with `wc -l`.

p036gio moves one recorded ceiling, re-derived with `wc -l`: `src/backend/gvfslist.rs` 458 to
538 for the exact gio wait (one channel message per chunk plus EOF, `recv_timeout` on the idle
budget, kill and reap on timeout with no join) and its overshoot-drift test copied from
`child.rs`. `src/gui.rs` 288 to 382 for the single-fork launch helper with its builder tests
stays under the hard cap; `src/prefetch.rs` 325 to 311 and `src/gvfsprefetch.rs` 328 to 306
for removing the two superseded spawners.

The 0.3.6 performance fixes, integrated, take `src/backend/gvfslist.rs` 538 to 549 (the post-EOF exit
deadline and the one-script-per-lifetime exact-wait test) and `src/backend/durable.rs` 422 to 439 (the
batched folder confirm the cross-device move uses), each re-derived with `wc -l`.

R5mb moves one recorded ceiling, re-derived with `wc -l`: `src/backend/opsreq.rs` 467 to 477 for
the regular-files-only batch gate with its same-thread single-item move. `src/backend/movebatch.rs`
349 to 385 for the identity-checked source removal, the completing cancel close and the test-only
force-copy seam, `src/backend/movebatch_tests.rs` 279 to 393 for the replacement, cancel and
transfer-level cases, and `src/backend/undo.rs` 301 to 309 for the size and mtime the re-check
reads, each inside its budget.

R6src round 2 moves five recorded ceilings, each re-derived with `wc -l`:
`src/backend/movebatch.rs` 385 to 428 for the fail-closed source re-check with its test-only
inspect-failure seam, `src/backend/movebatch_tests.rs` 393 to 466 for the unverifiable-source and
in-place-edit cases and the deterministic cancel transfer, `src/backend/opsreq.rs` 477 to 513 for
the test-only cancel-at seam that lands a cancel past the loop-top check,
`src/backend/opsreq/tests.rs` 422 to 460 for the cancel-on-the-last-item case, and `src/gui.rs`
407 to 432 for the injected warm job with its rendezvous test.

R7src moves two recorded ceilings, each re-derived with `wc -l`:
`src/backend/movebatch.rs` 428 to 456 for the gone-source arm that journals no step,
and `src/backend/movebatch_tests.rs` 466 to 501 for the vanished-source undo test.

Round 4 of the 0.3.6 review moves 2 ceilings (the errno test seam and the stale-handle test), each re-derived with `wc -l`: `src/backend/movebatch.rs` 456 to 466, `src/backend/movebatch_tests.rs` 501 to 528.

Nophotos pulls the phone Photos rail entry out of 0.3.6 and moves ten recorded ceilings down to
their re-derived `wc -l`: `src/backend/run.rs` 470 to 444, `src/backend/proto.rs` 466 to 285,
`ui/NetworkMounts.qml` 867 to 838, `ui/Pane.qml` 741 to 724, `ui/PaneWire.qml` 485 to 462,
`ui/Backend.qml` 435 to 400, `ui/Sidebar.qml` 576 to 566, `ui/WindowBody.qml` 551 to 546,
`ui/js/Focus.js` 366 to 359 and `tests/js/focus.js` 407 to 406. The deleted walk backend
modules, the rail-entry UI module and its suite leave no record behind, and neither do the
two walk wire requests.

ClipMarks and Names040 move one recorded ceiling, each count re-derived with `wc -l`.
`ui/Row.qml` 421 to 453 for the clipboard mark (the `clipMark` property, the `clipLoader`
built only on a clipboard row, the name-slot reservation and the cut-dim opacities) and the
middle-elision budget (`nameBudget` off the shared advance, `elidedName` for unmarked names).
The decisions went to the new `ui/js/ClipMarks.js` (42 lines) and `ui/js/Names.js` (40 lines),
each inside both budgets, rather than into `ui/js/Ops.js`, which keeps its recorded 367 with
no room to grow; `ui/js/Collide.js` and `ui/js/Focus.js` are untouched because the paste that
spends a cut already cleared the clipboard through `CollideHost.decide`. `ui/GridTile.qml`
stands at 202, `ui/ColumnRow.qml` at 214 and `ui/Theme.qml` at 398, all inside their budgets.

RecentDates moves two recorded ceilings, each re-derived with `wc -l` at the commit that
recorded it. `src/uischema.rs` 403 to 408 for the `highlightToday` key with its default,
rule and edge tests. `ui/Ipc.qml` 796 to 802 for the `rowDateColor` reader the live check
asserts through. The boundary itself went to the new `ui/js/RecentDates.js`, 34 lines
inside both budgets, rather than into `ui/js/Format.js`; `ui/RowDate.qml` takes the switch,
the start and the stamp at 32 lines, `ui/Row.qml` hands them down at 412 of its recorded
421, `ui/ViewState.qml` owns the midnight timer at 393 under the hard cap, and
`ui/js/Settings.js` takes the View row at 427, exactly its recorded ceiling.

On the 0.3.7 branch, today dates join the clipboard marks in `ui/Row.qml`, which goes from 453 to 456, re-derived with `wc -l` on the integrated branch. Later work leaves it at 444.

Density040 and GridStops move one recorded ceiling, re-derived with `wc -l`: `ui/js/Settings.js` 427 to 428 for the Tight density row with its hint and the Huge and Largest thumbnail stops. The maths went to the new `ui/js/Density.js`, 46 lines inside both budgets, rather than into `Theme.qml`, which stands at 400 at the hard cap; `ui/js/GridGeometry.js` takes the cell height at 22, `ui/GridTile.qml` at 203, `ui/GridArea.qml` at 277, `ui/ViewState.qml` at 395 and `src/uischema.rs` keeps its recorded 408 rather than any soft budget. Later work leaves `ui/js/Density.js` at 44, `ui/js/GridGeometry.js` at 21, `ui/GridArea.qml` at 279 and `ui/ViewState.qml` at 398, each re-derived with `wc -l`.

Buttons040 variant A moves four recorded ceilings, each re-derived with `wc -l` at the commit that
recorded it. `ui/OpenWithDialog.qml` 588 to 592 for the fixed Open primary, the rule-14 checkbox and a
search field ring that went again on 2026-10-03. `ui/PermissionsDialog.qml` 426 to 432 for the
fixed Apply primary and an octal field ring that went the same way. `ui/TrashView.qml` 467 to 474 for the dead Up
at 0.55 and the Back press. `ui/ChromeBar.qml` 438 to 448 for a path field ring that went with the others, the field
being the accent frame again. The control itself went to the reworked
`ui/DialogButton.qml` at 111 lines, its decisions to the new `ui/js/Buttons.js` at 45 lines and its
suite to `tests/js/buttons.js` at 41 lines, each inside both budgets, rather than into any dialog;
later work leaves them at 107, 52 and 54, each re-derived with `wc -l`.
`ui/TransferCard.qml` falls to 239 and `ui/PickerSave.qml` to 177 as their hand-built buttons
leave, and `ui/MenuActionDialog.qml` stands at 307, over the soft budget and under the hard cap.

Columns moves seven recorded ceilings, each re-derived with `wc -l`. `src/uischema.rs` 408
to 424 for the `columnsLimit` cap and the `columnWidths` map with its defaults, rules and edge
tests. `src/uistate.rs` 475 to 518 for the `ColumnWidths` rule, its rails validation and the
limit-and-widths patch tests. `ui/js/Settings.js` 427 to 430 for the View group's Columns view
limit segment. `ui/Pane.qml` 704 to 706 for the held rows the header's fits read. `ui/Ipc.qml`
802 to 808 for the live count, the two deeper ancestor centres and the stored widths, then to
813 for the header cell centre the edge-drag case clicks through. `ui/js/Focus.js`
339 to 345 for the F4 autofit route, and `ui/js/Keymap.js` 313 to 314 for its generated row.
The count, clamp and fit live in `ui/js/Columns.js` at 139 lines, the fit strings in the new
`ui/js/ColumnFit.js` at 32 lines, the grab zone in the new `ui/ResizeHandle.qml` at 40 lines with
its own `ui/qmldir` line, `ui/Header.qml` takes the handles and the fits at 346 lines and
`ui/ColumnsArea.qml` the ancestor columns at 373 lines, all inside their budgets; `ui/Theme.qml`
reads the stored widths at 399 lines, one over its last note and still under the hard cap.
Later work leaves `src/uischema.rs` at 421, `ui/Header.qml` at 355, `ui/js/ColumnFit.js` at 30
and `ui/ResizeHandle.qml` at 37, each re-derived with `wc -l`.

w037w2 takes `ui/Header.qml` 355 to 364 for the fit-metrics Loader with its sync-read
comment and the two autofit deactivations, and `ui/ResizeHandle.qml` 37 to 41 for the
accent-line Loader with its rest-only comment, each re-derived with `wc -l`; the suite is
the new `tests/headercost.sh` with `tests/headercost.qml` at 131, inside both budgets.

w037w2 round 2 takes `ui/Header.qml` 364 to 362 for the one-line comments, keeps
`ui/ResizeHandle.qml` at 41 with the Loader centred hairline-wide instead of filled, and takes
`tests/headercost.qml` 131 to 206 for the QQuick isType match, the hot-accent geometry check, the
at-rest Loader asserts and the two driven autofit release checks, each re-derived with `wc -l`.

0.3.7 integration records `ui/Theme.qml` at 401, re-derived with `wc -l`, where the button system and the
list columns each added their tokens.

The 0.3.7 replay onto the 0.3.6 head moves 8 ceilings, each re-derived with `wc -l`: `ui/ContextMenu.qml` 578 to 579, `ui/Ipc.qml` 813 to 818, `ui/Pane.qml` 724 to 728, `ui/js/Settings.js` 431 to 432, `ui/js/Menu.js` 335 to 338, `ui/js/Focus.js` 359 to 365, `ui/ChromeBar.qml` 468 to 477, `ui/Theme.qml` 401 to 405. Later work leaves `ui/js/Menu.js` at 337, `ui/js/Focus.js` at 364 and `ui/Theme.qml` at 415, each re-derived with `wc -l`.

w59 R2 takes `ui/Theme.qml` 415 to 414, re-derived with `wc -l`: `bodySmallGlyphMetrics` carried byte-identical inputs to `glyphMetrics`, so `bodySmallAdvance` aliases `root.glyphAdvance` and the second `TextMetrics` goes, with the token and every Grid and row output unchanged.

f037jump moves one ceiling, re-derived with `wc -l`: `ui/ChromeBar.qml` 477 to 478 for the one-line comment on the editor frame's single-hairline bottom inset, which centres the field in the strip so the folder-jump dropdown sits flush under it the way the Jump board draws it. The comment-style pass leaves it at 477.

f037logic moves three ceilings, each re-derived with `wc -l`: `src/uistate.rs` 518 to 554 for the per-entry folderSorts healing on read, the whole-pixel width rule and the tests pinning both, `ui/Backend.qml` 425 to 426 for the `hiddenLast` the peek request carries, and `src/backend/proto.rs` 285 to 287, under the hard cap, for the same field parsed off the wire.

f037r6 records one ceiling, re-derived with `wc -l`: `tests/js/columns.js` 298 to 317 for the first-echo peek key and the scoped re-ask checks, crossing the 300 hard cap and recorded rather than split; `ui/js/Names.js` 125 to 199 and `tests/js/names.js` 106 to 128 stay inside their budgets, `src/backend/peek.rs` 217 to 230 stays inside the soft budget, `ui/js/Columns.js` 178 to 184 stays inside its budget, `ui/Backend.qml` falls 426 to 424 inside its recorded 426, `ui/ColumnsArea.qml` keeps 400 at the hard cap and `ui/GridTile.qml` keeps 203. Later work leaves `tests/js/columns.js` at 310, `ui/js/Names.js` at 204 and `ui/js/Columns.js` at 183, each re-derived with `wc -l`.

The following f037hasvk entry records the former QML launcher, not the GPUI launch policy in `src/gui/gpui_renderer.rs`.

f037hasvk moves two ceilings, each re-derived with `wc -l`: `src/vulkan.rs` 620 to 722 for the hasvk-only decision (`is_hasvk_library`, `is_hasvk_intel`, `hasvk_only`) with its sysfs-fixture tests, and `src/gui.rs` 432 to 485 for the automatic-arm `LaunchRenderer` with its three probe tests; the file keeps one subject, what the launcher hands `qs`, and the decision adds no probe and no sysfs read to the launch.

w037w1 takes `ui/js/Names.js` 204 to 250 for the linear-time caption rewrite (one width pass with prefix sums, fast string path under `FAST_LIMIT`, shared elide and wrap cores, non-finite budgets hand through) with `tests/js/names.js` 128 to 196 for the frozen reference corpus and the non-finite pins (its speed is gated by the paired perf runs, not by wall-clock checks in a suite PKGBUILD check() also runs: on West the driven leg's CPU fell 35 ms and a 60-char caption about 19x), and the new `tests/js/namesreference.js` at 205 carries the frozen copy at afcd453f over the soft budget and under the hard cap, each re-derived with `wc -l`.

The review round 1 fixes move four ceilings, each re-derived with `wc -l`: `src/gui.rs` 485 to 497 for the renderer arms applied through `apply_renderer` and the tests that read their environment, `src/uistate.rs` 554 to 625 for map patches merged per entry with null forgets and their tests, `src/vulkan.rs` 722 to 728 for the CPU-type device skip, and `ui/Backend.qml` 425 to 431 for the map-entry writers and the listed path the sort reset reads. The true lengths, read off each commit piped to `wc -l`, are 98404bc7 400 and Sorting 1a4fb969 425 and f037logic 458113df 426 and 7425a142 425 and 132a9105 425 and b02c633d 426 and f037r6 4639025a 426 to 424 and 521b1432 424 to 425 and round 1 b49d0e6a 425 to 431, so the missing link is the +1 at 521b1432 and the chain ends at the recorded 431.

f037move moves five ceilings, each re-derived with `wc -l`: `src/backend/durable.rs` 439 to 574 for batch_syncfs with held descriptors, scoped release, syncfs_dir and its seams, `src/backend/copyfile.rs` 491 to 534 for the held success path and the batch-aware single-item confirm, `src/backend/movebatch.rs` 466 to 478 for the release plus syncfs confirm and the test-only remove log, `src/backend/durable_tests.rs` 766 to 830 for the mountinfo classification, large-file hold and finish-drain pins, and `src/backend/movebatch_tests.rs` 528 to 709 for the 64-file order log, failed-syncfs, cancel, copy-error and non-block pins; `src/backend/mountinfo.rs` 168 to 170 stays inside the soft budget for the entry source, `src/backend/opsreq.rs` keeps 512 inside its recorded 513 for the mut finish.

f037movefix moves six ceilings, each re-derived with `wc -l`: `src/backend/durable.rs` 574 to 631 for the settle_held primitive every confirm calls, the hold-at-cap syncfs with its sticky unsettled flag, the begin_from mountinfo helper and the success-only syncfs count, `src/backend/copyfile.rs` 534 to 524 for the primitive-owned single-item confirm, `src/backend/movebatch.rs` 478 to 469 for the primitive-owned batch confirm, `src/backend/durable_tests.rs` 830 to 1121 for the hold-at-cap, settle-order, rename, redo, failed-syncfs, failed-cap-finish, begin-order, sticky-drain and per-primitive drained-confirm pins, `src/backend/copyfile_tests.rs` 412 to 460 for the batch move_cross_device pins, and `src/backend/movebatch_tests.rs` 709 to 751 for the failed-cap 64-file pin; `src/backend/mountinfo.rs` keeps 170 inside the soft budget, and `src/backend/opsreq.rs` keeps 512 inside its recorded 513.

f037cancel moves two ceilings, each re-derived with `wc -l`: `src/backend/metareq.rs` 423 to 424 for the sandbox-pid watchdog kill beside the group kill, and `src/backend/thumbs.rs` 441 to 442 for the status-fd argv on the exec path; the kill tree itself is the new `src/backend/jail.rs` at 192, inside both budgets, `src/backend/sandbox.rs` keeps 300 inside the hard cap for the status-fd argv helper, and `src/backend/archivework.rs`, `src/backend/child.rs`, `src/backend/mediaprobe.rs`, `src/backend/workerlink.rs` and `src/tui/job.rs` stay inside their budgets.

f037cancelfix moves three ceilings, each re-derived with `wc -l`: `src/backend/jail.rs` 192 to 387 for the CLOEXEC status pipe, the owned-pid kill gate with its tests, the pre-kill bounded wait with the EOF 0-store and the named reader and gone bounds; `src/backend/metareq.rs` 424 to 416 for routing both sandbox kills through that gate and collapsing two stacked comments; and `src/backend/mediaprobe.rs` 219 to 216 for routing its watchdog kill through the same gate. `src/backend/sandbox.rs` keeps 300 and `src/backend/child.rs` keeps 272, both re-derived, over the soft budget and under the hard cap. The sentinel naming leaves `src/backend/jail.rs` at 389. Later work, the #211 archive jail split then U3, leaves `src/backend/sandbox.rs` at 365.

f037u11 moves three ceilings, each re-derived with `wc -l`: `src/backend/run.rs` 444 to 448 for the quit drain cancelling the slot and each detached job under one shutdown budget beside the thumbnail queue, `src/backend/opsdispatch.rs` 536 to 540 for the detached registry field, its init and the terminal arm that empties it, and `src/backend/opsreq/tests.rs` 460 to 461 for the convert call's two new arguments. The tracker itself went to `src/backend/opscancel.rs`, 87 to 134 inside both budgets beside `Live`, the flag threading keeps `src/backend/archivereq.rs` at 362 and `src/backend/archivework.rs` at 353 over the soft budget and under the hard cap, the archive tests moved out of line the way `opsreq/tests.rs` already was, leaving `src/backend/archiveops.rs` at 140 with its tests in the new `src/backend/archiveops_tests.rs` at 264, and the quit tests went to the new `src/backend/archivequit_tests.rs` at 290, over the soft budget and under the hard cap. Round 2 widens the registry to converts, which keep their CPU cap on the cancellable runner and get no UI cancel. Round 3 removes the dead blocking runner convert vacated and re-drives the cap pin through the runner convert uses, with a burner that counts its own CPU time. Round 4 keeps the one 25 s budget under the UI's 30 s quit deadline and pins it against ui/Backend.qml's quitDeadline. Round 5 has the event loop drop a job from the quit registry when it writes the job's terminal line (`OpMsg::DetachedDone`), so a drain that sees the registry empty has written every line, and pins the CPU cap each job actually runs under through the runner it calls.

u13 moves one ceiling, re-derived with `wc -l`: `tests/js/columns.js` 310 to 313 for the default-at-2560, stored-5 and narrow-window checks. `src/uischema.rs` keeps 421, `src/uistate.rs` keeps 625, `ui/js/Settings.js` keeps 432 and `ui/ColumnsArea.qml` keeps 400, each re-derived for the in-place fallback edits, and `ui/js/Columns.js` goes 183 to 185 for the default constant and its comment, inside its budgets; `docs/protocol.md` states no shipped limit, so nothing there moves.

e1rowcost moves three ceilings, each re-derived with `wc -l`: `ui/GridTile.qml` 203 to 208 for the rename `Loader` active only while renaming, the way `ui/Row.qml` builds its own editor, plus the same shared dim; and `ui/ColumnRow.qml` 209 to 211 for that same shared dim. `ui/Row.qml` goes 444 to 452: the four cells are plain `Text` elements binding straight to the row's own state, so the `RowMode`, `RowSize`, `RowDate` and `RowKind` files with their `ui/qmldir` lines are gone, `cellInk` serves the four cells plus the search location with one evaluation instead of five `cellColor()` calls, `dimOpacity` serves eight dimmed children with one ternary instead of eight, and `cellColor()` is gone with `ui/Ipc.qml`'s rowCellColor reading `cellInk` in one unchanged line. The growth is the four cells' own lines inside Row and one lead comment, less the inlined `clipCut`; the comments keep their original breaks rather than being joined to fit the old ceiling. The suite is the new `tests/rowcost.sh` with `tests/rowcost.qml` at 121, inside both budgets, registered in `tests/run-all.sh` beside `grid-gap`; `tests/js/rowcells.js` pins the diet at 57 lines and the today-lift checks moved into `tests/js/recentdates.js`, each inside its budget.

e6 columnscost moves two ceilings, each count re-derived with `wc -l`: `ui/ColumnsArea.qml` keeps 406 for the two ancestor `Loader`s active only while their count shows them, with the grandparent and great-grandparent `itemAt` readers routed through the Loader's item under a null check; the parent column stays always built, and every other reader (rowsFor, peeks, focus, drag targets) names no pane id. `ui/ColumnRow.qml` 211 to 215 for the clipX and clipExpectedX test seam, functions so no row at rest binds to name geometry; the mark, dim and elision draw exactly as before. The suite is `tests/columnscost.sh` with `tests/columnscost.qml` 175 to 299, over the soft budget and under the hard cap, for the positive 4 and 5 column case (ancestors built, bound to rows, itemAt non-null, then gone again at 3) and the marked versus unmarked clip x check; the measured counts are pinned.

e5byid moves three ceilings, each re-derived with `wc -l`: `src/gui.rs` 499 to 501 for the `qsregistry::prune_dead` call in `exec_qs` and `pick` before the builder, so no Command builder touches the runtime dir. The prune itself goes `src/qsregistry.rs` 180 to 192 for the divergent-link fixture (by-id/spoof live while by-shell/flea/spoof points at by-id/target) with its untouched asserts, inside both budgets, with `SHELL_ID` and `PICKER_SHELL_ID` beside `paths::ENTRY`; `src/paths.rs` 124 to 135 for the ShellId contract test that include_strs both boot files, inside the soft budget. Flea deletes its own dead Quickshell registry entries because Quickshell keeps them forever: `prune_dead` removes every dead `by-id` entry of Flea's own shells but the newest `KEEP_DEAD`, dead by Quickshell's own lock test, keeping `qs log`'s last crash reachable.

w5 rowaudit moves no ceiling, each count re-derived with `wc -l`: `ui/Row.qml` keeps 452, `ui/List.qml` keeps 292, `tests/rowcost.qml` 121 to 164 for the clip rare-state phase. Per-row gains since 0.3.6 (98404bc7), each with the commit that added it and its verdict:

| gain | commit | objects at rest | verdict |
|---|---|---|---|
| clipMark/clipPx props, List markForRow | b0f33b6 | 0, empty clipboard early-returns | keep |
| clipLoader Loader, inactive unless marked | b0f33b6 | +1 shell, builds nothing | keep, already deferred |
| nameBudget/elidedName, elideMiddle | b0f33b6 | 0, fast-path string scan | keep |
| cellInk/dimOpacity folding cellColor, clipCut | 89115b4 | 0, fewer evaluations | keep, the fold |
| eight dimOpacity opacities | 89115b4 | 0 | keep |
| date RecentDates.isRecent call | 04485bf1, e24 short-circuits on the switch | 0, never entered when off | keep |
| Scroll.contentWidth delegate width | a783cc5 | 0 | keep |
| dirSizes wantsSizes gate | 9e3e199 | 0 | keep |

Nothing was removed: the only object a Row at rest gained is the inactive clipLoader shell, and a List-level delegate variant would trade that one shell for a second delegate shape; the today call and the clipboard lookup both return before any work when their switch is off. `tests/rowcost.qml` pins the rare states instead: a scissors row dims and builds over idle, a copy row builds undimmed, clearing returns to idle.

w8 colroot moves two ceilings, each re-derived with `wc -l`: `ui/ColumnsArea.qml` 406 to 410 for the root-stops-the-climb gate (parentShown/grandparentShown/greatGrandparentShown off `Columns.ancestorShown`, the refreshNeighbours ask gate, the blank-but-width-kept ancestor slots and the null-while-hidden Ipc readers); `tests/js/columns.js` 313 to 356 for the w8 checks (ancestors at /, /home, /home/gm, the no-equal-neighbour sweep, Left at / opening nothing and the area gating pins). `ui/js/Columns.js` 185 to 227 for ancestorParent/ancestors/ancestorShown, over the soft budget and under the hard cap.

ddtarget moves one ceiling, re-derived with `wc -l`: `ui/js/Focus.js` 364 to 365 for the Marks import carrying the lone-selection follow on the eight plain-move cases, each call appended to its case's own line so the import is the only added line. `ui/js/Marks.js` 66 to 76 for follow, `ui/js/Selection.js` 50 to 58 for the lone flag with follows, `ui/js/Tabs.js` 292 to 299 for the snapshot follows with the only() restore, `ui/js/Grid.js` 32 to 33 and `ui/js/PreviewKeys.js` 85 to 86 for their follow calls, each inside its budget; the suite is the new `tests/js/ddtarget.js` at 166, inside both budgets, registered in `tests/js/harness.qml` at 170.

pathretry moves two ceilings, each re-derived with `wc -l`: `ui/ChromeBar.qml` 477 to 479 for the `pathFailed` bool and the `shouldNavigate` gates on `commitEdit` and the jump's `onChosen`, and `ui/WindowBody.qml` 546 to 547 in the budget for a file that measured 545 to 547, its hunk adding the comment plus the binding and nothing else. The retry input is the failed listing and not the shown one: `ui/js/Nav.js` `pathFailed` answers true only on `listingState` `error` with no search, no Trash and no listing in flight, so the same line retries an error and stays a no-op settled, in Trash, in search and in flight, while a different path always navigates into `Nav.open`'s own refusal there. The decision itself is `ui/js/PathBar.js` `shouldNavigate`, 228 lines over the soft budget and under the hard cap; `ui/js/Nav.js` keeps 279 over soft for the eight-line `pathFailed`; `tests/js/pathbar.js` takes the nineteen checks at 251 over soft.

trashrow moves one ceiling, re-derived with `wc -l`: `ui/Sidebar.qml` 566 to 567 for the `RailKeys` import the Trash row cursor rule reads; the rule itself is `RailKeys.trashCursor`, tested in `tests/js/railkeys.js`.

w037w17 moves one ceiling, re-derived with `wc -l`: `ui/ColumnsArea.qml` 410 to 425 for the folder data hold (the `Swap` import, the single-shot `folderFallback` at `Swap.HOLD_MS`, the `folderDataHold` early return with its restart, the stop on every other move, and the `showFolderOnPeek` landing in `onPeeked`); `ui/js/Columns.js` 227 to 239 for `folderDataHold` and `showFolderOnPeek`, over the soft budget and under the hard cap, and `tests/js/previewswap.js` 70 to 95 inside both budgets.
e18 moves one ceiling, re-derived with `wc -l`: `ui/ColumnsArea.qml` 425 to 431 for the column hairlines (`thirdShown`, one `showDivider` per pane with the active pane following the preview column); the shared ink is the new `ui/Divider.qml` at 9 lines, `ui/ColumnPane.qml` keeps 340 inside the hard cap for the `showDivider` prop and its edge line, `ui/Sidebar.qml` falls 567 to 564 using the same component, and `tests/columnscost.qml` keeps 384 over soft for the N-1 divider checks.

The hairline merged onto the Columns row unit records one ceiling, re-derived with `wc -l`: `tests/columnscost.qml` crosses the hard cap at 416 as the arithmetic of the two units, the row unit's layout-count probe and the hairline's N-1 divider checks, recorded rather than split because both pin the same Columns delegate cost.

e19 round 2 moves one recorded ceiling down, each count re-derived with `wc -l`: `ui/ChromeBar.qml` 479 to 478 for the one-line `shouldNavigate` gate comment (a settled same path stays a no-op to keep the selection, a failed or locked one retries). `ui/js/Nav.js` keeps 279 with `pathFailed` answering true for `locked` beside `error` under the same guards, so a folder fixed through the Locked tile retries on same-path Enter. `tests/js/pathbar.js` 251 to 254 for the two locked retry checks, `tests/js/ddtarget.js` 223 to 221 for the hidden-first filtered follow case (shown [1,2]) and its one-line header, `tests/js/filterfixture.js` 107 to 106 and `ui/js/Marks.js` 83 to 82 for their one-line mirror comments, and `tests/ui.sh` carries the stride-exact grid leg of case_ddclick (61 files, cursor equals `gridColumns`).

e24 moves one ceiling, re-derived with `wc -l`: `ui/Row.qml` 452 to 453 for the one-line short-circuit comment, so the off path never enters the today library; the binding reads the switch first and the call carries `true`.

The drop-frame merge records one ceiling, re-derived with `wc -l`: `ui/Row.qml` 453 to 454, the frame and label now one Loader (a row at rest builds 18 objects, the 0.3.6 count, pinned in tests/rowcost.qml) and the two one-line comments that keep the frame token and the label placement.
w037w20 moves one ceiling, re-derived with `wc -l`: `ui/ColumnsArea.qml` 431 to 435 for settling the data-held empty hero (the `shouldSettleHero` gate with its entrance skip and mark settle in `onPeeked`); `ui/EmptyState.qml` 129 to 131 for the `animateEntrance` gate, `ui/FleaMark.qml` 86 to 89 for `settle`, `ui/js/Columns.js` 239 to 249 for `shouldSettleHero` over the soft budget and under the hard cap, and `tests/js/previewswap.js` 129 to 138 inside both budgets.

w037w23 moves one ceiling, re-derived with `wc -l`: `ui/ColumnsArea.qml` 435 to 440 for ending the leaked picture hold (the `isFileRow` file-load guard, the `thirdSwap.cancel` in the `folderFallback` trigger and in the `showFolderOnPeek` landing); `ui/js/Columns.js` 249 to 255 for `isFileRow` over the soft budget and under the hard cap, `ui/SelectionPreview.qml` 257 to 262 for the folder guards, and `tests/js/previewswap.js` 138 to 173 inside both budgets. w20's entrance skip stays: a data-held empty landing still appears async after a wait, so its entrance would animate a late arrival.

e26 moves one ceiling, re-derived with `wc -l`: `ui/Row.qml` 454 to 465 for the review round 1 fixes (the today switch leaving the library to its caller, the drop label's `dropReserve` the name's own margin spends so a long name never overprints it, and the four function seams the rowcost drop phase reads them through).

e30 moves one ceiling, re-derived with `wc -l`: `ui/Row.qml` 465 to 472 for the review round 2 follow-ups (the drop reserve measured from the label's own implicitWidth with the hidden-cell room subtracted, so a fitting name keeps its width, and the dropExtra seam beside the four rowcost readers).
e31 moves three ceilings, each re-derived with `wc -l`: `ui/ColumnPane.qml` 346 to 348 for the two per-column budgets (`nameBudgetPlain` without the chevron slot, `nameBudgetChevron` with it) and the delegate pick by the `showChevron` condition; `tests/columnrow-geom.qml` 391 to 396 for the dir row at index 2 with `selectedIndex: 2`, the budget-param fit checks and the plain plus chevron tight checks at 366 and 853, active and peek; `tests/js/names.js` 217 to 221 for the two-budget pins and the chosen-directory handoff check.

w037w26 moves one ceiling, re-derived with `wc -l`: `ui/ContextMenu.qml` 579 to 582 for the locked-empty refusal gate (the `lockedRefusal` read in `openLocked` that emits `refused` instead of placing an empty frame); `ui/js/LockedMenu.js` 43 to 51 for `LOCKED_REFUSAL` with `lockedRefusal`, `tests/js/menu.js` 263 to 273 for the shipped-hidden refusal pins, all inside their budgets.
w037w27 records one ceiling, re-derived with `wc -l`: `tests/columnrow-geom.qml` 396 to 410 for the three pane-built chevron-budget picks (a file row under the cursor keeps the plain budget, a directory row off the cursor keeps it, a lifted directory row takes the chevron budget, each with fit and tight checks), the checkTight short-fixture guard and the dead index fallback removal; `ui/ColumnPane.qml` keeps 348 for reading the row flag (`cell.showChevron`, which never reads `nameBudget`, so no binding loop); `tests/js/names.js` falls 221 to 219 for the one anchored whole-binding check that replaced the three polarity-blind hits.
w037w25 moves one ceiling down, re-derived with `wc -l`: `ui/ColumnsArea.qml` 440 to 438 for handing the live picture to the folder's wait (the data-hold cancel goes, the stale-show guard and the fallback force take two lines back). `tests/columnsfolder.qml` stands at 256, over the soft budget and under the hard cap, for the kept-picture phase b; `tests/js/previewswap.js` stands at 198 inside both budgets for the handoff pins.
e32 moves one recorded ceiling, each re-derived with `wc -l`: `ui/Row.qml` 472 to 483 for folding the clip mark into the drop Loader (one Loader active on drop or clip, the drop component drawing the mark too) and folding the cut dim into the drawn colours (cellInk, name, icon, search and date through dimmed, the thumbnail keeping its opacity, MatchText wash multiplying the incoming alpha); `ui/ColumnRow.qml` 225 to 248 inside the soft budget for deleting the content wrapper, the always-built drop frame and label, and the clip Loader in favour of one Loader for all three, with the dim folded the same way; `ui/MatchText.qml` 91 to 92 inside its budget for the wash preserving the dim; `tests/rowcost.qml` 279 to 309 and `tests/columnscost.qml` 384 to 385 over soft for the lower object ceilings (row 18 to 17, column row 20 to 17) with the drawn-colour dim checks and the clipboard drop mark; `tests/columnrow-geom.qml` 396 to 395 over soft for reading name, size and mark alpha instead of content opacity; `tests/js/rowcells.js`, `tests/js/recentdates.js` and `tests/js/names.js` inside their budgets for the dimmed today lift and the Loader-folded geometry pin.
e33 moves one ceiling, re-derived with `wc -l`: `ui/Pane.qml` 728 to 729 for the one-line `viewMode` wire into the header. `ui/Header.qml` 362 to 367 keeps inside the hard cap for the one `handlesLoader` gating the four edges on list view, header shown, not dual, `sortable` and `pane !== null`, with each handle placed by x off its cell; `tests/headerhandles.qml` at 149 carries the headless pin.

The integration of those units records the actual merged ceilings after e32, e33 and w25: `ui/ColumnsArea.qml` 438, `ui/ContextMenu.qml` 582, `ui/Row.qml` 482, `ui/Pane.qml` 729, `tests/columnrow-geom.qml` 409. Each count is re-derived from the merged files; duplicate budget entries from the West pick are removed. The headerhandles and listcost suites are registered in both the aggregate runner and flea-ci.

e32-r2 moves one recorded ceiling, each re-derived with `wc -l`: `ui/Row.qml` 483 to 468 for replacing the two explicit Component resources with one inline Item factory under the one drop/clip Loader (frame, label and mark as conditional children, so a row at rest builds 17 objects) and scoping dropExtra to the mode gap alone; `tests/rowcost.qml` 309 to 314 over soft for the clip-right-edge clears label check and the cellInk differs from foreground guard; `tests/js/recentdates.js` keeps 96 lines for the exact dimmed reverse lift check; `ui/ColumnRow.qml` keeps 248 inside the soft budget, untouched.

e32-r3 keeps the recorded ceiling, each re-derived with `wc -l`: `ui/Row.qml` keeps 468 with the clipRight visible Glyph proof; `ui/ColumnRow.qml` 248 to 250 at the soft budget for splitting the Loader in two (the wash Loader ahead of the content, the label and mark Loader behind it in document order so it paints above, no explicit Component) with the stackingOk order seam and the visible mark clipX proof; `tests/columnscost.qml` 385 to 394 over soft for the wash behind content stacking check; `tests/rowcost.qml` keeps 314; `tools/flea-file-budget` keeps every recorded ceiling.

The row-repair integration records `ui/Row.qml` at 468 lines after the earlier comment join; the e32 unit note above keeps its own 468-line provenance. The merged file is the measured ceiling.
e37 moves three ceilings, each re-derived with `wc -l`: `ui/js/Focus.js` 365 to 372 for the shared sidebar chord (`sidebar` joins the window actions answered before the rail dispatch) and the `railHidden` handoff a hidden focused rail owes the listing; `ui/Pane.qml` 729 to 731 for the one-line `onRailHiddenChanged` wire and its comment; `tests/js/focus.js` 406 to 430 for the Ctrl+B hide and handoff pins with the hidden-rail Tab guards. `ui/js/PlaceMenu.js` 63 to 72 and `tests/js/placemenu.js` 75 to 125 carry the rail handoff open and its pins inside their budgets. Round 2 aligns same-folder Open with rail Enter through `RailKeys.openFrom`, so a ready folder takes focus with no new listing while a refused busy open stays on the rail; comments joined to single lines throughout. Round 4 guards the handoff to the active pane, re-derived with `wc -l`: `ui/js/Focus.js` 372 to 373 and `tests/js/focus.js` 430 to 451 for the inactive-ownership pins (active list/grid/columns take their own listing, an inactive rail view and an already-list pane move nothing).
w28 moves two ceilings, re-derived with `wc -l`: `src/uistore.rs` 483 to 540 for the clippy incompatible_msrv fix (the `flock(2)` helpers `lock_exclusive`, `try_lock_exclusive` and `unlock` replacing `File::lock`, `try_lock` and `unlock`, which need Rust 1.89 over the 1.77 floor, each a single shot like the original's `cvt`, plus the held-lock try pin) and `src/backend/localsend.rs` 403 to 405 for the relinquished probe handle (`mem::forget` after the pid marker, so the PDEATHSIG stand-in outlives its parent with no allow). `src/shelf.rs` 303 to 328 for the `absolute()` 1.77 spelling of `std::path::absolute` with its contract pins, `src/backend/copymanifest.rs` 371 to 373 and `src/backend/undo.rs` 309 to 311 for the ENOTEMPTY const each, and `src/shelf_tests.rs` 180 to 198 with `src/backend/copymanifest_tests.rs` 168 to 185 for those pins, all inside their budgets; every other touched file keeps its line count.

e39 moves one ceiling, re-derived with `wc -l`: `tests/js/columns.js` 356 to 367 for the neighbour-gate pins (`neighbourAsks` narrow/wide/empty/root checks, the fresh-list source pins and the folder-wait `stopCap` pin) and the runColRoot refresh-gate reword. `ui/js/Columns.js` 255 to 263 for `neighbourAsks`, `ui/ColumnsArea.qml` 438 to 435 for the fresh-gate refresh and the folder-wait `stopCap`, `ui/PreviewSwap.qml` 242 to 245 for `stopCap`, all inside their budgets; `tests/columnsfolder.qml` 271 to 393 for the windowed capture-gated holds, the IMAGE-stubborn file rows, the wait-pinned keptName (identity holds only across unanswered waits; a landing or fallback hides the preview and clears its data by onCanReadChanged design) with peeked-rows checks, and the w25 kept-landed-bounded phases; the new `tests/columnspeekgate.qml` at 189 carries the windowed width/path/root/hidden first-peek pins and is registered in `tests/run-all.sh`.
e39 moves two ceilings, re-derived with `wc -l`: `tests/js/columns.js` 367 to 378 for the folder-hold wiring pins, and `tests/columnsfolder.qml` 393 to 396 for the honest manual-bypass wait (network storage holds the frame on listing facts, Ctrl+Space queues one load before the folder move, MANUAL trace witnesses loaded 0 cursor 1 ready waiting manual holding started) and the HOLD_MS-derived restart window. `ui/PreviewSwap.qml` 245 to 252 for the `folderHold` guard on `check()` and the cap expiry; `ui/ColumnsArea.qml` keeps 438 for the `folderWaiting` predicate and binding; `ui/js/Columns.js` keeps 263.

w34 moves one ceiling, re-derived with `wc -l`: `ui/Row.qml` 468 to 472 for the assignable shared name budget (assigned plus local fallback for PickerList and drop targets, ordinary rows share List plain and clip budgets, local is a function so ordinary rows pay no per-row floor binding); `ui/List.qml` 300 to 320 inside the hard cap for the shared plain and clip slots with exact drawn geometry; `tests/listnamebudget.qml` at 280 over soft for the real List probe over resize, dual, hidden and stored widths, pinned-20 text size, tight density, clipboard and filter with Picker and drop fallbacks.

w34-r2 holds those ceilings with comment joins only and no logic change; the fixture builds its pinned-20 mode through TextSize.nearest with a baseSize 20 assert, switches density tight with density and densityRatio asserts, and escapes the wide-glyph codepoint instead of emitting it.

e41 adds neighbour background-menu intent and landing guards. Re-derived integration ceilings: tests/js/columns.js 482, ui/ColumnsArea.qml 476, ui/Pane.qml 735, ui/PaneWire.qml 463; the recorded ColumnsArea ceiling 483 covers the unit variant, and the merged head is 476. The existing e39 gate checks remain alongside the new ColumnMenu checks.
w36 moves one ceiling, re-derived with `wc -l`: `tests/js/focus.js` 451 to 456 on integration for the Pane railHidden wire pin (Source import with the handler line, labeled wire pin not execution); `tests/listcost.qml` 245 to 254, `tests/rowcost.qml` 314 to 334, `tests/columnscost.qml` 394 to 416 and `tests/js/names.js` 219 to 222 stay inside their caps. R2 uses the actual drawn glyphs (Row direct-Glyph match, ColumnRow markItem) so glyph and markSlot opacity mutants RED.

e41 records its ceilings, each re-derived with `wc -l`: neighbour-column backgrounds navigate to the drawn directory and open its background menu once the rows land. `ui/ColumnPane.qml` keeps 353 over the soft budget and under the hard cap for the peek background signal and its route; `ui/ColumnsArea.qml` keeps 459 inside its recorded 483 with the routing delegated to the tested decision; `ui/Pane.qml` keeps 735 for the pending intent and its one-line opener; `ui/PaneWire.qml` 463 to 468 for dropping both deferred menus only at the terminal-listing boundary; `ui/js/Nav.js` keeps 290 over soft with the thin consume/clear wrappers and the unrelated-hop drop guard; the decisions live in the new `ui/js/ColumnMenu.js` at 111 inside both budgets; `tests/js/columns.js` 467 to 518 for the executed routing, stale-keeps/failure-drops lifecycle and wiring-order pins; `tests/ui-columns-background.sh` at 166 carries the five live New Folder surfaces.

e41-r4 integration records tests/js/columns.js 533 and ui/ColumnsArea.qml 456, retaining the existing neighbour gate and focus checks alongside the new routing and failure-boundary tests.

e43 records one ceiling outside the tool's own scan, re-derived with `wc -l`: `tests/hook-gate.sh` at 595 lines, over the 400 hard cap the scan gives `.rs` and `.qml` files (`.js` and `.mjs` get 300). The scan does not read shell suites, so this is a recorded rationale rather than an exception entry: one file holds every hook-gate case (commit rules, message adapter with normalization agreement, guard, installer, stub clippy transports with concurrency, and real git/hk wiring), because scattering them across per-checker suites would re-create the uninvoked-suite defect `tests/run-all.sh` exists to close. `tools/flea-commit-msg` stands at 153 lines; the scan reads no extensionless tool, so that count is stated, not budgeted. The r10 canonical rewrite leaves both counts re-derived with `wc -l`: `tests/hook-gate.sh` at 613 lines for the cleanup matrix and stored-agreement pins. The r13 attribution repair leaves `tests/hook-gate.sh` at 684 lines for the compound-credit, generated-by and overlapping-stream pins with `tools/flea-commit-rules` at 214 lines for the word-boundary verbs and exact-name credits, each re-derived with `wc -l`. The r14 token repair leaves `tests/hook-gate.sh` at 716 lines for the Claudette, parenthesized, qualified-machine and company-email pins with `tools/flea-commit-rules` at 216 lines for complete-token providers and name-only AI identity, each re-derived with `wc -l`. The r15 brand repair leaves `tests/hook-gate.sh` at 725 lines for the brand-name CLI pins with `tools/flea-commit-rules` at 225 lines for brand tokens and brand compounds, each re-derived with `wc -l`. The r16 verb repair leaves `tests/hook-gate.sh` at 736 lines for the generated-using and billing-prose pins with `tools/flea-commit-rules` at 224 lines for the precise verb phrases, each re-derived with `wc -l`. The r17 filename repair leaves `tests/hook-gate.sh` at 755 lines for the filename-masking, non-Latin credit and hyphen-brand pins with `tools/flea-commit-rules` at 224 lines for the masked spans and Unicode word splitting, each re-derived with `wc -l`. The r18 qualifier repair leaves `tests/hook-gate.sh` at 764 lines for the underscore-brand range plus adapter pins with `tools/flea-commit-rules` at 224 lines for the non-word-plus-underscore split, each re-derived with `wc -l`. The 0.3.9 merge-hook repair leaves `tests/hook-gate.sh` at 953 lines for the open-merge and real-merge pins with `tools/flea-commit-msg` at 173 lines, from 152, for the MERGE_HEAD parents, each re-derived with `wc -l`; `tools/flea-commit-rules`, untouched by it, measures 357 lines, raised from the r18 record of 224 by 65a4c161's contributor-history rules.

w34-r5 answers the cold review (identifier presence admits a comma-call arm and a condition-only arm) and takes tests/js/listbudget.js 31 to 77 with a scoped ternary parser pinning each arm exactly: drop tests dropTarget with only the measured fallback, the inner test names the assignment, the assigned arm is the bare assignment, the fallback stays measured; both R2 branch mutants go red on that one check and the baseline holds 13 of 13.
e41 R5/R6 records execution provenance without moving production: `tests/js/columns.js` 518 to 577 for compiling the actual PaneWire onFailed callback from shipped source and running it under realistic doubles (stale/sort preserve both intents with the listing in flight, scan drops both and ends the listing, a dead backend drops both at once) plus the executed routeBackground sample showing same-folder opened; `ui/js/ColumnMenu.js` keeps 111 with the corrected sample showing same-folder opened. R6 joins the onFailed test comment to one line. R7 adds the parser sample and the source-length bound with its unterminated onFailed throw, leaving `tests/js/columns.js` at 580.

e41 R7 integration records tests/js/columns.js at 618, retaining all e39 neighbour, e47 real Qt guard and focus checks alongside the actual PaneWire failure callbacks.

w64 R2 moves two ceilings, each re-derived with `wc -l`: `src/backend/durable.rs` 631 to 661 for the held-file clone baseline (the first held file is cloned once before any close, sharing its pre-write description, then originals close in parallel, syncfs runs on the clone and the clone drops on every path, with clone failure sticky unconfirmed); `src/backend/durable_tests.rs` 1121 to 1248 for the clone lifetime, clone-failure and clone-syncfs-failure pins. `src/backend/movebatch.rs` keeps 469 and `src/backend/movebatch_tests.rs` keeps 751 with no added line.

Tabs040 moves three recorded ceilings, each re-derived with `wc -l` at the commit that
recorded it. `ui/js/Tabs.js` 299 to 323 for the pane-level `move` and `moveCurrent` over the
new `ui/js/TabMove.js`, which holds the pure reorder, step and insertion math at 34 lines
inside both budgets rather than raising that ceiling further. `ui/js/Keymap.js` 314 to 320
for the generated `{`, `}`, `[`, `]`, ctrl-shift-pageup and ctrl-shift-pagedown rows. `src/tui/actions.rs`
1021 to 1035 for the TUI's own move arm. `ui/TabBar.qml` takes the drag state, the `DragHandler`,
the ghost and the insertion bar at 266, over the soft budget and under the hard cap.

t2-tabrestore moves seven recorded ceilings, each re-derived with `wc -l`: `src/uischema.rs` 439 to
484 for the `lastTabs` key with its `Rule::LastTabs`, the `MAX_LAST_TABS` cap and the edge tests beside
the existing ones; `src/uistate.rs` 625 to 653 for the `is_last_tabs` validator beside `is_a_place`;
`ui/js/Tabs.js` 326 to 378 for `remembered`, the pure `restorePlan` and the `restoreItems` snapshots;
`ui/js/Settings.js` 440 to 450 for the Last folder hint spliced under its control; `ui/ViewState.qml`
398 to 404 for the `rememberTabs` writer beside `rememberLastPath`, entering the tool's list as the one
file this unit pushes over the hard cap; `ui/WindowBody.qml` 547 to 564 for the tab write beside the
path write, the `rememberTabStrip` the primary pane's `onTabsChanged` signal owes (a strip
reassignment only, never a cursor move), and the startup restore beside the single open; and
`tests/js/settings.js` 319 to 334 for the hint's presence-only-under-Last-folder pins. The suite is
the new `tests/js/tabrestore.js` at 101, inside both budgets, registered in `tests/js/harness.qml`
at 176; `restoreItems` goes through the same `snapshot()` `openNew` records, so the suite asserts
equality with a fresh tab rather than literals. Tabs are per pane and dual keeps two
panes, but dual startup keeps its own pair: only the single view remembers and restores the strip, and
the TUI never reads the start setting, so it restores nothing.

ClickAndRefresh moves eleven recorded ceilings, each re-derived with `wc -l`. `src/uischema.rs` 421 to 439 for
`escapeUp`, `openMode` and `clickRename` with their defaults, rules and edge tests. `ui/js/Settings.js` 432 to 440
for the Cursor escape-up check and the Opening open-mode segment with the slow-click check greyed under single
mode. `ui/js/Focus.js` 373 to 388 for the reload route and the escape-up gate. `ui/Pane.qml` 735 to 753 for the
three settings mirrors, the reload count, the slow-click stamp and the context-aware `showRow` dispatch.
`ui/ColumnsArea.qml` 459 to 465 for the slow-click rename in the active column, `ui/List.qml` enters the tool's
list at 416 for the slow-click rename and the context `showCursor`, and `ui/GridArea.qml` enters it at 405 for the
slow-click rename. `ui/js/Keymap.js` 320 to 322 for the regenerated reload bindings, over Tabs040's rows. `tests/js/focus.js` 456 to 521
for the escape-up gate and the reload route, and `tests/js/settings.js` enters it at 319 for the new rows. The reload notice went to the new `ui/js/Reload.js`,
the three-row context to the new `ui/js/ScrollOff.js` and the slow-click window to `ui/js/Tap.js`, which stays
inside its budgets; their suites are `tests/js/reload.js`, `tests/js/scrolloff.js` and `tests/js/slowclick.js`.


Sidebar040 moves eight recorded ceilings, each re-derived with `wc -l`. `ui/Sidebar.qml` 553 to
661 for the Recent rail row (the `showRecent` gate, the Home split, the history Loader with its
watcher cache, and the favourites drag reorder with its insertion line). `ui/Pane.qml` 704 to 739
for the `recentMode` listing (the mode, the return, the guards and the header wire).
`ui/Row.qml` 456 to 461 for the `recenting` name split with Used beside it. `ui/SidebarRow.qml`
stays inside its budget at 257 for the reorder drag and its two insertion bars.
`ui/SettingsFavourite.qml` stays inside its budget at 118 for the 19 px mark slot and the 24 px
handle and remove boxes. `ui/KeymapSheet.qml` stands recorded at 585 for the four-section query
(actions, menu rows, places, recent files) with its query field that appears on the first typed key.
`ui/Header.qml` stays inside its budget at 186 for the Used title and the hidden Mode and Kind.
`ui/js/Settings.js` 427 to 430 for the Built in Recent row.
`ui/js/Focus.js` 339 to 343 for the Recent reveal, escape and write guards. `ui/js/Tabs.js` holds
its 300 hard cap by calling into the new `ui/js/RecentMode.js`, 125 lines inside both budgets,
rather than carrying the tab logic itself; the sheet query went to the new
`ui/js/SheetQuery.js`, 195 lines inside both budgets, rather than into the generated
`ui/js/Keymap.js`, which is never hand edited. `ui/Ipc.qml` 802 to 807 for the `recentMode`,
`recentFrom` and `keymapQuery` readers. `src/uischema.rs` 408 to 412 for the `showRecent` key,
off by default, with its rule and default test. `tests/js/focus.js` 404 to 405 for the new field
on its stub panes; `tests/js/recentmode.js` at 159, `tests/js/sheetquery.js` at 78 and
`tests/js/sheetcandidates.js` at 79 hold the mode, the rank and the candidates.

Ported onto the 0.3.6 release head, the same change re-derives to `ui/Sidebar.qml` 669,
`ui/Pane.qml` 799, `ui/js/Focus.js` 387, `ui/js/Settings.js` 443, `ui/js/Tabs.js` 321,
`ui/Ipc.qml` 823, `ui/WindowBody.qml` 559, `ui/SidebarRow.qml` 340, `ui/Header.qml` 355,
`src/uischema.rs` 446 and `tests/js/focus.js` 473, each recorded in tools/flea-file-budget;
the 0.3.6 rail restructure carries the network and photos opens through the window host,
so the port adds only the Recent row's `recentRequested` signal and never the old
`networkOpened` or `photosOpened` pair.

P3 ports that change onto this head, each re-derived with `wc -l`: `ui/Sidebar.qml` 564 to
672 for the Recent rail row (the `showRecent` gate, the Home lead/rest split, the history Loader
with its watcher cache, and the favourites drag reorder with its insertion line). `ui/Pane.qml`
735 to 770 for the `recentMode` listing (the mode, the return, the guards, the chrome name and the
header wire). `ui/Row.qml` 474 to 478 for the `recenting` name split with Used beside it.
`ui/SidebarRow.qml` keeps inside the hard cap at 338 for the reorder drag and its two insertion
bars. `ui/SettingsFavourite.qml` keeps inside its budget at 118 for the 19 px mark slot and the
24 px handle and remove boxes. `ui/KeymapSheet.qml` stands recorded at 585, over the 400 hard cap, for the
four-section query (actions, menu rows, places, recent files) with its query field that appears on
the first typed key. `ui/Header.qml` keeps inside the hard cap at 391 for the
Used title and the hidden Mode and Kind. `ui/js/Settings.js` 432 to 435 for the Built in Recent row.
`ui/js/Focus.js` 373 to 377 for the Recent reveal, escape and write guards. `ui/js/Tabs.js` 299 to
302 for the resting-path and dropOverlay calls into the new `ui/js/RecentMode.js`, 125 lines inside
both budgets, rather than carrying the tab logic itself; the sheet query went to the new
`ui/js/SheetQuery.js`, 195 lines inside both budgets, rather than into the generated
`ui/js/Keymap.js`, which is never hand edited. `ui/Ipc.qml` 818 to 823 for the `recentMode`,
`recentFrom` and `keymapQuery` readers. `ui/WindowBody.qml` 547 to 549 for the chrome's Recent name.
`ui/PaneWire.qml` 468 to 471 for the floor and fsinfo guards. `ui/List.qml` 400 to 402 for the
`recenting` wire, recorded rather than split. `src/uischema.rs` 421 to 425 for the `showRecent` key,
off by default, with its rule and default test. `tests/js/focus.js` 456 to 457 and
`tests/js/settings.js` 298 to 301, the second recorded rather than split, for the new fields and the
Recent row pins; `tests/js/recentmode.js` at 159, `tests/js/sheetquery.js` at 78 and
`tests/js/sheetcandidates.js` at 79 hold the mode, the rank and the candidates. The Photos roll is
gone on this head, so the port drops the prepared roll-clearing lines and `ui/js/Photos.js` stays
deleted; the rail menus, eject marks and auto-hide rail are main's and are carried untouched. The
sheet ranks all four sections in order and `SheetQuery.rank` holds their exact-place, exact, matched
and keyed buckets.

kb1b (17f14f7d) moves ten recorded ceilings, each re-derived with `wc -l` at the commit that
recorded it. `tests/js/focus.js` 522 to 595 for the Escape climb landing-mark, armed-pair and
sheet-snapshot pins. `tests/js/menu.js` 335 to 348 for the hidden Copy as and Paste as lone-flyout
pins. `tests/js/tap.js` enters the tool's list at 317 for the single-click tap-count suite, over the
300 hard cap and recorded rather than split. `ui/ContextMenu.qml` 625 to 675 for the lone-flyout
state the c and P keys open while their rows hide. `ui/Pane.qml` 992 to 998 for the Recent paste
refusal in pasteLink. `ui/PermissionsDialog.qml` 589 to 627 for the multi-row card with its
accumulated inspect and skip notes. `ui/Row.qml` 478 to 479 for the Recent location branch, railed
in ea0f9a7d on the same merged head. `ui/js/Focus.js` 408 to 439 for the deliberate-marks Escape
and sheet-snapshot dispatch. `ui/js/Menu.js` 425 to 436 for flyoutEntries over the Copy as and Paste
as leaves. `ui/js/Tabs.js` 390 to 399 for the pending restore carried across a reorder. kb1c's
comment cuts then left every one of those files under its ceiling, and kb1d took `ui/Pane.qml` 998
to 1000 for the two sort declarations Recent hands back. This round takes `ui/Pane.qml` 1000 to
1003 for the hop restore in openWithoutHistory and its pane route, and `ui/Sidebar.qml` 675 to 677
for the asker list a history read answers one by one.
The held-row guard records `ui/ContextMenu.qml` at 693 lines after restoring the original submenu glyph function and comment, with live main and flyout press checks and an owed-refresh flag instead of the stale counter; the batch Permissions read-only IPC fields take `ui/Ipc.qml` from 842 to 854 lines. The flyout-close hook takes `ui/ContextMenu.qml` to 694, the held-window ask for a search takes `ui/js/Nav.js` from 303 to 308, and the Permissions040 distances for several items take `ui/PermissionsDialog.qml` from 629 to 634.

Paste into the query lines (issue 287) moves four ceilings, each re-derived with `wc -l`: `ui/Pane.qml` 1073 to 1076
for `clipboardText()`, the one read of Quickshell's clipboard text the "/" filter and the search line make on Ctrl+V or
Shift+Insert, `ui/js/Filter.js` 259 to 262 and `ui/js/Search.js` 356 to 359 for each line's paste branch into the
shared `ui/js/Input.js` `pasteInto`, and `tests/js/search.js` 309 to 336 for its cases (first line only, control
characters dropped, one generation per paste, empty and missing text).

Advfix-picker records `ui/PickerWindow.qml` 706 to 778, each re-derived with `wc -l`: the grid view
with its thumbnail plan and the persisted `pickerView` (706 to 770), the scroll-ask follow-up that
re-plans newly visible tiles (770 to 776), and the named coalesce interval and window lead the two
views share (776 to 778).

The picker sort writes (PR #281) and the gui tab digits (PR #284) move three ceilings, each re-derived with `wc -l`:
`ui/PickerWindow.qml` 779 to 781 for the folder sort and default sort `requestSort` now writes, `tests/js/picker.js`
from the 300 cap to 306 for those writes, the case that must write nothing (the same order again) and the two that
write only the default sort (Recent, no folder), and `tests/js/keymap.js` 309 to 312 for the gui digit pins in the
listing and in two contexts where a digit stays unbound.

MenuAdditions040 moves sixteen recorded ceilings, each re-derived with `wc -l`
against the 0.3.8 integration head. `ui/js/Menu.js` 337 to 399 for the Copy as
and Paste as flyouts with their leaves, Show original and Invert selection with
their availability rules, and the multi-row Permissions entry, over the 300 hard
cap and recorded rather than split: the inventory, its availability and its
flyouts are one subject, and the leaves carry the board's own glyphs.
`src/backend/opsdispatch.rs` 540 to 719 for the link, link-target and
permissions-batch operations with their journal entries and the dispatch tests
that prove one undo removes every created link. `ui/Pane.qml` 788 to 869 for the
Copy as, Paste as, invert, show-original and multi-permissions routes with the
menu's new bindings. `ui/PermissionsDialog.qml` 432 to 589 for the multi-row
card, its mixed bars, its note and its one-step Apply. `ui/PaneMenuActions.qml`
407 to 443 for the Copy as leaves, Show original, Paste as links and invert
dispatch. `ui/ContextMenu.qml` 584 to 620 for the copy/paste flyout entrance,
the leaf letters and the keyHint-gated flyout hint. `ui/js/Ops.js` 371 to 409
for the Copy as clipboard flow and the link status line. `ui/PaneWire.qml` 468
to 486 for the linked and link-target replies. `ui/Backend.qml` 431 to 435 for
the two new reply signals. `ui/js/Focus.js` 373 to 387 for the new listing and
menu actions. `ui/js/Settings.js` 432 to 434 for the four new Menus switches.
`ui/js/Keymap.js` 322 to 335 for the generated listing and menu bindings.
`ui/WindowBody.qml` 547 to 551 for the batch dialog route. `src/backend/run.rs`
448 to 454 for the three new request arms. `src/uischema.rs` 421 to 422 for the
hidden list the new rows ship in. `tests/js/menu.js` enters the tool's list at
307 for the flyout, availability and multi-selection pins, over the 300 hard cap
and recorded rather than split. The new `ui/js/CopyAs.js` (57 lines) and
`src/backend/link.rs` (185 lines) sit inside their budgets rather than growing
`ui/js/Format.js` and `src/backend/ops.rs`; `ui/js/Marks.js` 82 to 114 takes
invert, `ui/js/Permissions.js` 11 to 36 the multi summary, `ui/js/Collide.js`
93 to 105 the link question and `ui/js/Messages.js` 97 to 104 the two replies.

Advfix-backendops round 2 moves two recorded ceilings, each re-derived with `wc -l`:
`src/backend/opsdispatch.rs` 719 to 1068 for the link leftover reporting (the inspect and remove
helpers with their test-only fault hook, the named-leftover failure with its test) and the
usable_dest refusal pin, and `src/backend/permissions.rs` 477 to 545 for the link, busy and
permissions-batch operations, their undo steps and their tests (540 at the lk1 merge, recorded at
543 without re-deriving the 545 HEAD).

e80 optional preview candidate records `ui/Preview.qml` at 490 with its existing scoped ceiling, `ui/SelectionPreview.qml` at 302, `ui/js/PreviewSettle.js` at 14 and `tests/js/previewswap.js` at 267, each re-derived with `wc -l`. The exact `tests/preview-settle-live.qml` ceiling is 450, the file at 450 lines against its recorded cap of 450, for the real Window parent, production-shaped meta and selection signals, runner-provided readable images, gate diagnostics and fresh close/reopen checks. It preserves 38 automatic and 3 seeded manual checks, the 120ms timer and <200ms duplicate bound, storage and no-swap gates, identity refresh, visibility restoration and the exact picture-capture queue order. Its runner generates a tiny JPEG with the existing ffmpeg dependency and copies it into eight names inside each fresh marked sandbox and requires exit 143, one clean DONE, exact PASS counts, no FAIL and no warnings. Native acceptance remains with the controller.

The drag verbs and the slow-click rename move nine recorded ceilings, each re-derived with `wc -l` at the commit that recorded it. `0c77b1bf` (Finder verbs between Flea windows) takes `ui/js/Drag.js` 302 to 346 for the verb, offer and modifier decisions and `tests/js/drag.js` 301 to 363 for their pins, with `ui/GridArea.qml` 410 to 411, `ui/List.qml` 435 to 436 and `ui/Row.qml` 478 to 479 for the one drag wire each. `86343a01` (offer copy out, keep refused rows dark) takes `tests/js/drag.js` 363 to 398 for the copy-out offer and the refused-row pins. `5cec3768` (a slow-click rename keeps the scroll still) takes `tests/js/ops.js` 430 to 448 for the context pins, `ui/PaneMenuActions.qml` 458 to 468 for the context-carrying rename route and `ui/js/Ops.js` 438 to 439 for the context argument. `aab6ba79` (the round 1 harness settle) takes `ui/Ipc.qml` 832 to 833 for the one reader it added. `tests/js/drag.js` and `ui/js/Drag.js` sit over the 300-line JS hard cap and are recorded rather than split: the verbs and their pins are one subject.

The menus lane (a slow click ends with any key or action, and the menu's Rename refuses a moved selection) moves four recorded ceilings, each the real `wc -l`: `ui/Pane.qml` 1022 to 1024 and `ui/js/Focus.js` 433 to 435 for the one cancel each, and `ui/PaneMenuActions.qml` 464 to 465 and `ui/js/Ops.js` 425 to 426 for the three-route rename decision (`tests/js/ops.js` stays at 511: its two source-text pins gave way to the driven `tests/menu-snapshot-retire.qml` checks). `tests/js/slowclick.js` passes the 300-line JS cap at 308 for the live-editor pins and takes a recorded row, the real `wc -l`, rather than a compressed body.

The stage2 merge of fs1 and fs5 records `ui/js/Devices.js` at 366, fs1's udisks hide rules beside fs5's
`mediaRemovable` for the USB power-off chain, and `tests/js/devices.js` at 303 for both units' pins, each over the
300 hard cap and recorded rather than split, re-derived with `wc -l`.

The mounted-loop rail fix (an opened .iso in DEVICES) on the 0.3.11 stage moves four recorded ceilings, each re-derived with `wc -l`:
`ui/js/Devices.js` 405 to 440 for the mounted-loop pseudo test, the loop flag on the walk and the row, mounted parents with children, and
`ejectCommand`, which checks the same non-empty backing file before detaching after any unmount status and exits apart when that detach fails,
`ui/DeviceMounts.qml` 537 to 540 for a loop row's `-u` eject route around the power-off chain and its
failed-detach verdict, and
`tests/js/devices.js` 406 to 437 for the not-loop pin on a real stick and the mounted-whole stick fixture, and `tests/js/mounts.js` 349 to 359 for the loop menu checks beside the stage's Unmount and Flash image rows. The loop cases and the driven DeviceMounts exit paths live in `tests/js/loopdevices.js`.
The fix keeps the 168 first-frame units and raises `tests/startup-units.txt` from 1,627,609 to 1,630,211 bytes, re-derived by summing `wc -c` over its units: `DeviceMounts.qml` adds 324 bytes, `js/Devices.js` 1,942, `js/Eject.js` 290, `js/Menu.js` 25 and `js/Mounts.js` 21. The DeviceMounts allowances in both unqualified-read profiles follow the final source; its missing-module rows retain their original symbols and reasons at the derived lines, while the present-module profile has no DeviceMounts allowances.

The stage4 merge records the merged ceilings, re-derived with `wc -l` at
the merge: `tests/js/watch.js` 354 (us1's kill-sweep pins beside xw4r2's two-window settle pins) and `ui/Pane.qml` 1013
(xw4r2's settler wiring beside stage2's Anchor import and drag state). The merged undo ceilings are also re-derived
with `wc -l`: `src/backend/undo.rs` 612 and `src/backend/undoshare_tests.rs` 532. The duplicate `src/backend/iomount.rs` row
is gone: two rows made the tool read the ceiling as two numbers, fail its comparison and skip the file.

The mgb merge-resolution pass records `src/backend/undo_tests.rs` at 423, re-derived with `wc -l`: its round 4
pins legacy records without birth time through rebase, move, copy and new-file undo, which belong beside the undo
journal's own tests rather than in a second file.

sg1 records nine narrowly changed ceilings, each re-derived with `wc -l`: `src/backend/undoshare_tests.rs` 513 to 514
and `src/uischema.rs` 500 to 501 split fused function bodies back into separate lines; `tests/js/focus.js` 728 to 735
adds DEL and normal-letter event regressions; `ui/Pane.qml` 1009 to 1011 exposes its existing wire to the reload
dispatcher and the live drag state; `ui/OpenWithDialog.qml` 607 to 608 and `ui/js/Focus.js` 434 to 435 import the
shared printable helper. `ui/List.qml` 436 to 437, `ui/GridArea.qml` 411 to 412 and `ui/ColumnsArea.qml` 477 to 480
expose the live drag state used by the existing slow-click tests. Global limits and all checks remain intact.

The sg1 merge into int re-derives three ceilings with `wc -l`: `src/backend/undoshare_tests.rs` 533 and
`ui/Pane.qml` 1015 add sg1's line splits and wire alias to the stage4 sizes, and `ui/OpenWithDialog.qml` 608 keeps sg1's helper import.

The xw5r2 merge into int re-derives every exception ceiling with `wc -l`, one row per file. The
joined watch keeps marks by identity, the failed paths and locate anchors still list and end, and
the reload requests changed-row counts only when asked. `ui/Pane.qml` is 1018 lines for the writable
`dragHolding` and awaiting-paths holds beside the readonly `dragActive`, true while a drag is held or the live view reports one;
`ui/PaneWire.qml` is 577 for tagged anchor replies and the count-free watch caller.
`tests/js/drag.js` is 405 with both sides' drag pins, and `tests/js/xwwatch.js` is 312 with every
cross-window case. `ui/js/Anchor.js` is recorded at 393, over the 300 hard cap, because the joined
file owns the watched, delete and preference anchor contracts together; `ui/js/AnchorHold.js` is
119, keeping the count request and reload notice across deferred paths resolution.
`tests/js/xwrl4.js` is 263, over soft and under hard, with the row-height, clamp, grid and delayed
counted-reload pins. `ui/PaneSwap.qml` is 186, applying the watched anchor with row height before
the preference anchor. `tests/xwsettings-tabs.qml` is 416 for the native immediate-reload, kept-file and selection-clear pins, preserving the two-window watch coverage under xw5. Global limits and checks remain unchanged.

The 0.4.0 merges of batches B, D and E into int re-derive their conflicted ceilings with `wc -l`; each ceiling is the merged file's length, where both sides grew a file under its own review: `src/backend/run.rs` 1177, `src/backend/proto.rs` 499, `src/backend/thumbs.rs` 561, `src/backend/dirsizeworker.rs` 577, `src/backend/watch.rs` 555, `src/backend/thumbreq.rs` 472, `src/backend/thumbspec.rs` 479, `src/backend/officepdf.rs` 423 and `src/backend/run_session_tests.rs` 544. Batch B's locale pin moves two mx2 files after that record: `src/figurehelper.rs` 178 to 177 for launching qjs through `locale::command`, and `tools/vendor-js/build.sh` 43 to 47 for exporting `LC_ALL=C.UTF-8` and unsetting `LANGUAGE`. Global limits stay unchanged.

The x5m round 3 fixes re-derive the touched ceilings with `wc -l`: `ui/js/Anchor.js` is 405 for
request-scoped locate IDs, separate send statements and the unfinished-anchor hold;
`ui/PaneWire.qml` is 575 and `tests/js/xwwatch.js` is 310 after folding the cited comment blocks
and updating the locate reply fixture. The new `tests/js/xwanchor-races.js` is 129 lines and
needs no exception. `tests/xwsettings-tabs.qml` remains 416. Global limits and all checks remain intact.

The x5m round 4 fixes record `ui/PaneWire.qml` at 579 lines, re-derived with `wc -l`, for
ending the open directory's anchor after a window refusal without losing the error line or cursor.
The race suite is 183 lines inside both budgets, with locate-ID range and window-refusal pins.
Global limits and all checks remain intact.

mdfast-r2 moves one ceiling: `ui/PreviewMarkdown.qml` 847 to 867, re-derived with `wc -l`, for the unplaced theme probe (a `Loader` that exists only for a
document with figures) and the warm request that carries both kinds' themes to `FigureService.warm`, so the warm query names the cache keys the asks will use.
`src/figurehelper.rs` grows 162 to 174 and `ui/vendor/figure-helper.mjs` 107 to 116 for the `--report` flag, `ui/FigureService.qml` 397 to 400 for the keyed warm query, at its 400 cap, and `src/figurebuild.rs` at 327 against its soft 250, which only warns. Global limits and all checks remain intact.

mdfast-r3 moves one ceiling: `ui/FigureService.qml` 400 to 405, re-derived with `wc -l` and `git diff --numstat`: the idle retry of a store still active after its stop (refused, or draining and perhaps restarted for a queued put) adds a comment, an `if` and a `restart` and keeps the `disk.stop();` line (3), `warmKeys`, the keys of the last warm query that the store suite compares with the keys a placed figure puts, adds 3 (a comment, the property and the assignment), and the warm comment joined to one line takes 1 off: 3 + 3 - 1 = 5. `tests/figure-store.qml` is 298 against its soft 250, which only warns. Global limits and all checks remain intact.

mx2 renders Markdown maths and Mermaid in a sandboxed quickjs-ng helper. The sizes and the sandbox hash below are a dated record of the commits that moved them, not a live contract; `tools/flea-file-budget` enforces the current ceilings of every listed file except `ui/vendor/figure-helper.mjs`, which it skips with the rest of `ui/vendor/`. Each was re-derived with `wc -l`: `src/figurehelper.rs` at 178 for the pure qjs and vendor resolution (`qjs_from` and `resolve_with`, with `qjs_path` and `resolve` the thin env-reading wrappers) with its env-free tests in `src/figurehelper_tests.rs`, the jailed argv with its three read-only binds and the 127 refusal; `ui/FigureService.qml` at 405, then 420 for the Gantt day a dated figure is asked, keyed and drawn for (`datedTheme`), then 421 for `cached` dating the theme it looks up, for the lazy Process with its stdin and SplitParser, the ticket deadlines with the timeout kill, the deadline timer running only while waiting holds a ticket, the 64-entry LRU with its key mirror, the idle exit and the 127 latch; `ui/js/FigureWorker.mjs` 645 to 619 (the 0.3.9 de-slop deleted the worker's unused copy of the cache key, `cacheKey`, `themeKey`, `tableDigest` and `CACHE_MAX`, because `FigureService.cacheKeyOf` builds the only key, plus two dead checks; before that 632 to 645, when mathsize dropped the display-scale constant and mermaid-r1 and mermaid-r2 added the two advance tables to the key and to the request), which is 513 after deleting everything that only existed for the Qt worker engine plus 85 for the canvas's left trim, its tspan lines with SVG's nearest dy and its per-class glyph advances, plus 33 for baking each dy into its y because QtSvg ignores dy, keeping the post-processing both node and qjs import, then merged with the md stack's theme-role, canvas and marker post-processing, then 619 to 486 (pele 2026-10-18: the Pele post-pass replaced beautiful-mermaid's, and the bundle entry now resolves every colour, a label halo's `color-mix` too, so the worker's own resolver went), then 486 to 536 (pele 2026-10-19: `checkSafe` reads every attribute value in either quote style with its character references decoded, `decodeReferences` and `attributeError`, and `inAttributes` confines the `currentColor` passes to attribute values), then 536 to 558 (pele 2026-10-19: `checkSafe` became an allowlist, 57 lines in and 35 out: the corpus vocabulary lists and `styleError` came in with the namespace, data-name and listed-name checks of `attributeError` and the whole-tag read of `checkSafe`, and the element, document-type and style-element checks it replaces went, as did `outlineOf`'s polyline case, which the allowlist never passes); the helper itself is the new `ui/vendor/figure-helper.mjs` at 116, and `tools/flea-file-budget` reads `ui/js/FigureWorker.mjs` like any `.js` file while it excludes `ui/vendor/` outright. `src/backend/sandbox.rs` 365 to 401 (source sha256 4a732e3e123e01ee68dae16d2cb4cd623a87a13e4aeb067872bc12f64477319f) for `wrap_readonly_extra` with its nothing-writable bind list; the 0.3.11 HTML change adds only `pub use super::htmlsandbox::wrap_html;` and its following blank line to the 399-line source at `723b235c8f1ae640d6de5079e2de47e9df32a8d3`, leaving the figure sandbox implementation byte-identical. Its existing 401-line recorded composition exceeds the unchanged hard cap of 400 and is retained by `tools/flea-file-budget`; `src/main.rs` 365 to 395 for the dispatch (361 to 391 before the copy pass added its four `copysrc_tests` module lines above `main`), the same, where 367 was the stack's own, the stage's clip and tear-off dispatch adds 28, PR #248's `icdexclude` and `jsonmembers` module lines the next two and the `vkprobecache` module line one more to 398, and moving `flea --ui-state` into `src/uistatecli.rs` (50) brought it to 352, the `--unlock` dispatch with its module line five more to 357, the run card's `--run`, `--run-terminal`, `--open-text` and `--open-handler` dispatch with its three module lines and four usage lines twelve more, and the blank line between the two dispatch blocks one more, to 370; the flasher's `flea flash` verb adds five and folding `--favourites`, `shelf` and `flash` into one `match` takes seven back, to 368; the picker guard `flash_picker` with its test module, one usage line and the relative start and reveal resolution add 22, to 390, and the `procsignal` module line one more, to 391. `tests/markdown-figures.qml` 495 to 399 for the service suite (answers, cache hit with no new helper line, idle exit, timeout restart, 127 latch and fence, the deadline-timer stopped checks, and the FIGPSS phases with the FIGHELPER peak), leaving its recorded ceiling with nothing over it; `tools/vendor-js/build.sh` 27 to 43 for dropping the assembler check with the classic worker it assembled, refusing a missing bundle target before the download, then applying the beautiful-mermaid patch. Deleted with nothing left behind: `ui/vendor/figure-worker.js` and `tools/vendor-js/assemble-figure-workers.py`.

The columns-watch work records two ceilings, each re-derived with `wc -l` at the commit that recorded it: `ui/Ipc.qml` 880 to 882 for the read-only `columnNames` and `columnPeekNames` readers, and `ui/ColumnsArea.qml` 483 to 491 for the `drawnNames` and `peekNames` functions behind them, which the native `colwatch` case (`tests/ui-colwatch.sh`, ui:colwatch) reads to see a side column's rows. The in-flight return fix (`ask` gains `rearm`, ask counts replace the ask set in `ui/js/Columns.js`, now 292 lines) moves no ceiling: `ui/ColumnsArea.qml` stays 491, corrected to 493 by the pre-capture askCursorThumb call (r35-asks). Global limits and all checks remain intact.

rflake 2026-10-05 (the exact-wait test compared least overshoots against a 2.5 ms bound and missed 3 in 12 loaded runs at 2.51, 4.44 and 3.49 ms, scheduler spikes under saturation, never the product) moves one ceiling, re-derived with `wc -l`: `src/backend/gvfslist.rs` 549 to 560 for the hardened estimator (64 samples with two warmup pairs, per-side lower quarter instead of least, same GAP, SLOWEST_CAUGHT, threshold and attempts; the restored 20 ms poll loop still fails it at 4.99 ms). Global limits and all checks remain intact.

polltest 2026-10-06 replaces both poll-boundary timing tests with deterministic wait-count gates (one blocking poll per child exit in `src/backend/child.rs` 280 to 254, whose pidfd wait now also reaps gio after EOF in place of a 1 ms `try_wait` look, and one recv per gio chunk plus EOF, then that one exit poll, in `src/backend/gvfslist.rs` 560 to 500), each re-derived with `wc -l`.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `src/backend/gvfslist.rs` 500 to 513 for a failed exit wait that names its OS error, the test that pins that sentence, and the test that tells the idle deadline from the exit deadline by the exit wait it counts.

clipjoin 2026-10-05 records `src/clip/watch_end_tests.rs` at 406, re-derived with `wc -l`: the waiter-join pin reads each waiter thread's `PF_EXITING` flag from `/proc` (`waiters_joined`, three named stat constants) and holds a stopped waiter for `WAITER_STOP_HOLD_MS`, beside the end tests it guards rather than in a second file. Global limits and all checks remain intact.

cliphunt 2026-10-05 moves one ceiling, re-derived with `wc -l`: `src/backend/menu_actions.rs` 560 to 641 for `request()` answering each outcome of the new one-slot queue (a displaced snapshot is answered as cancelled, a full slot as still running, a closed one as stopped) and three tests pinning a queued snapshot displaced by a newer one, queued work kept, and the reopened snapshot answered end to end. The queue lives in `src/backend/menu_slot.rs`; the worker holds a guard that closes it when the worker returns or panics. `tests/menu-clipboard-hunt.qml` is 258 lines, over the soft budget with a warning only, for the menu-state evidence its stage-12 timeout prints. Global limits and all checks remain intact.

Issue #217 moves one ceiling, re-derived with `wc -l`: `tests/js/devices.js` 303 to 366 for the multi-boot fixture with real parttype GUIDs and the checks that the system disk's siblings follow Show unmounted drives, its plumbing and root leaf stay hidden, and the mounted and unmounted menus.

mdfid2 records one ceiling, re-derived with `wc -l`: `ui/js/MdDocument.js` 299 to 311 for the HTML heading route (the one heading check with its flush, block and align lines).
MergeFolders ports the f4882ac0 folder-merge unit onto this head, each re-derived with `wc -l`: `src/backend/opsreq.rs` 560 to 597 for the folder-fold dispatch through the shared landing chain, the merge place, count and into-name calls, the MergeDone send and its enum arm; `src/backend/opsdispatch.rs` 2204 to 2212 for the merge terminal report through the borrowed line; `src/backend/opsreq/tests.rs` 484 to 489 for the merge terminal pin off its own line with the red-then-green batch-order test beside it in `src/backend/merge_tests.rs`; `src/backend/proto.rs` 378 to 383 for the one `collisions` arm parsing both words into its merge flag; `src/backend/undo.rs` 606 to 627 for the emptied-folder step with its reverse arm and the merge-top constructor whose undo refuses outside the window that made it; `src/backend/durable.rs` 790 to 801 for the merge-layer touch count; `src/backend/run.rs` keeps 719 for the guarded two-arm question dispatch; `ui/Backend.qml` 472 to 477 for the card flag, the walk answer, the merged counts and `into`; `ui/PaneWire.qml` 586 to 591 for the Collide import and the done-line call; and `tests/js/ops.js` keeps 511 with the merge line checks beside it in `tests/js/collidemerge.js` at 105. The walk and its cards live in `src/backend/merge.rs` at 250, the landing, manifests and emptied-folder records in `src/backend/mergeapply.rs` at 293, and the link walk in the new `src/backend/collidelink.rs` at 53, so none takes a row; that split freed `collide.rs` to carry real `Policy` methods and end at 372 with no row, and `redo.rs` and `undocodec.rs` sit exactly at the 400 hard cap with only one-line calls each. `ui/js/Ops.js` keeps 426: the merged status line and the done line moved to `ui/js/Collide.js` at 162 as whole `%1`/`%2` templates filled in one place with the segments joined once, and `tests/js/collide.js` keeps 293 for the five-button card. Four adaptations the port forced: the apply side bundles landings in `LandCtx` and the terminal line borrows its `OpMsg`, so the clippy baseline stays 18 with no allow; the fold closes an open move batch first and reports through the shared landing match, so deferred items keep index order; the emptied-folder step rides the shared journal's `re` codec arm; and the second card spends the cut through the clip owner, never `ClipMarks` directly, with Merge never offered on a link transfer and the shared `DialogButton` untouched. The review fix that keeps deferred moves out of the merge count until they land grows two rows: `src/backend/opsreq.rs` 597 to 601 for the `close_merged` call after every batch close, and `src/backend/movebatch.rs` 474 to 477 for the `kept_ok` tally a landed deferred item adds; its pins sit in `src/backend/mergefix_tests.rs` at 190, so `merge_tests.rs` keeps 395 with no row.
Mergecopy moves two ceilings, re-derived with `wc -l`: `src/backend/opsreq.rs` 601 to 608 for one deferred trash session per transfer, begun by its first Replace and settled once when the batch ends, and `src/backend/collide_replace_tests.rs` 487 to 492 for the imports its two single-replace tests need now that they drive `replacing_deferred`. The batch tests live in the new `src/backend/replacebatch_tests.rs` at 75.
Replace261 takes no budget row; each file was re-derived with `wc -l` and split by concern rather than raised. The Trashed step's journal record (the settle-time `before` URI set and `time` an unattributed step carries) is encoded and decoded by `encode_step` and `decode_step` in `src/backend/trash.rs`, the way `mergeapply` owns its emptied-folder record, so `src/backend/undocodec.rs` falls from 400 to 395 with one-line calls; `trash.rs` ends at 262 because its tests moved to `src/backend/trash_tests.rs` at 278, which also holds the round-trip pins, so `src/backend/undoshare_tests.rs` keeps its 533 row at 530. The deferred Replace session (`Deferred` and `replacing_deferred`, with the lazy before list, the up-front refusal, the settle retry and the unresolved marking) moved from `src/backend/mergeapply.rs` to its child `src/backend/replacedefer.rs` at 150, re-exported so callers are unchanged, leaving `mergeapply.rs` at 316; and the orphan, partial, fifo and out-of-space pins sit in `src/backend/hometrashfix_tests.rs` at 148, so `src/backend/hometrash_tests.rs` keeps 375. The Replace pins of a merge (one Trash list per merge, the old file put back, the up-front and vanished-destination refusals, the settle retry and the unresolved marking) sit in `src/backend/mergereplace_tests.rs` at 221, a child of `src/backend/mergefix_tests.rs`, which ends at 193.

Drops ports the hover-open, autoscroll, FAT-names, clipboard-image and crumb and Columns-parent drop unit onto the merge head and records twelve ceilings, each re-derived with `wc -l` and each thin wiring in a host already over its cap: `src/backend/opsreq.rs` 597 to 599 for the `Pasted` reply variant, `src/backend/opsdispatch.rs` 2212 to 2213 for its one arm landing the journal entry through `pasteimage::land`, `src/backend/run.rs` 719 to 720 for the `pasteimage` arm, the `fat` field riding the existing `collisions` arm, `src/uischema.rs` 499 to 501 for `openFoldersWhileDragging` and its rule (its edge checks sit in `tests/uistate.sh`), `ui/Backend.qml` 477 to 480 for the `fatnames` signal with its sample line, `ui/js/Settings.js` 456 to 459 for the View check, `ui/ChromeBar.qml` 472 to 475, `ui/ViewState.qml` 536 to 538, `ui/ColumnsArea.qml` 491 to 493, `ui/PaneWire.qml` 591 to 592, `ui/Pane.qml` 1043 to 1044 and `ui/WindowBody.qml` 651 to 652 for the setting's read, the crumb pane and the peek rows' `dropScope`, each one line or two. The FAT answer rides the existing `collisions` round trip, so no standalone request exists: `src/backend/fatnames.rs` (234 lines) holds the filesystem test, the rename rule and the answer, `src/backend/pasteimage.rs` (248) the image paste, `src/backend/collide.rs` ends at 389 and `src/backend/proto.rs` at 387 with no row, and their tests sit in `src/backend/collide_fat_tests.rs` and `tests/js/drops.js` with `tests/js/dropsflow.js`. The card, the crumb target and the timers are built on first use (`ui/FatNamesConfirm.qml`, `ui/CrumbDrop.qml`, `ui/HoverTimers.qml`), and the card words are templates in `ui/js/Collide.js` at 185, so no first-frame file imports a new module and `ui/js/Drag.js` is untouched.

BulkRename ports 61dc5a36 onto int d79462fc, each count re-derived with `wc -l` against d79462fc: `src/backend/opsreq.rs` 560 to 562 for the BulkRenameDone variant, `src/backend/opsdispatch.rs` 2204 to 2209 for its landing arm, `ui/Pane.qml` 1050 to 1074 for the bulk signal with the bool pair beside openPermissions, the act and menu routes through it, the askPaths reply and the one-line batch verdict, `ui/Backend.qml` 472 to 483 for the bulk signal with its sender and sample, `ui/Ipc.qml` 886 to 895 for the card state reader, `ui/WindowBody.qml` 660 to 670 for the card property with its first-use builder, the two handler words, the guard word and the ipc wire with no Loader and no Connections, `ui/js/Ops.js` 426 to 439 for the bulk paths branch and the bulkDoneLine templates, `ui/js/Menu.js` 454 to 457 for the multi-row Rename enable, `ui/js/Messages.js` 116 to 118 for the bulkrenamed route, `ui/PaneWire.qml` 586 to 588 for the one-line batch reply into the pane, `tests/js/menu.js` 515 to 517 for the multi-row Rename pins, `tests/js/ops.js` 511 to 514 for the bulkDoneLine singular and plural pins, `tests/js/harness.qml` 221 to 223 for the bulkrename and bulksheet suite rows, `tests/protocol.sh` 1002 to 1032 for the swap, chain, refusal, unchanged and undo pins, `src/backend/run.rs` 718 to 719 for the one-line bulkrename arm, `src/backend/proto.rs` 382 to 389 for the variant and its parse arm, and `ui/js/Errors.js` 165 to 169 for the bulk sentence. The batch itself is the new `src/backend/bulkrename.rs` at 253 lines, inside both budgets for the plan, the occupant staging and the slow-write routing with its BulkOutcome alias, and its tests are the new `src/backend/bulkrename_tests.rs` at 166 lines, inside both budgets for the swap, chain, cycle, replaced-source and journal pins; its decisions are the new `ui/js/BulkRename.js` at 100 lines, inside both budgets for the WORDS templates with counts, reasons, the UTF-8 name length, footer and title beside the board strings; the card is the new `ui/BulkRenameDialog.qml` at 370 lines, over the soft budget and under the hard cap for the count-model names editor with its private-file terminal flow and direct backend accept, and its old-names column is the new `ui/BulkOldNames.qml` at 36 lines; the sheet fallthrough is the new `tests/js/bulksheet.js` at 17 lines, proving a non-rename sheet action still reaches the shared dispatch; and the card suite is the new `tests/js/bulkrename.js` at 119 lines with the card-title and name-length pins, each inside both budgets. The run-card block and the stacked-tree paragraph the old unit carried are dropped: this tree holds no run card, so only the bulk hunks ported.

Tags moves ceilings on int `d79462fc`, each re-derived with `wc -l` and each only on a file already over the cap, by thin wiring: `ui/Pane.qml` 1050 to 1060, `ui/Sidebar.qml` 670 to 684, `ui/ContextMenu.qml` 738 to 746 (two of them hold a flyout at the menu width while its rows build, as `rowsBuilding` does for the card, so the Tags flyout's fit reads its rows once instead of looping), `ui/Row.qml` 482 to 489, `ui/PaneWire.qml` 586 to 589, `ui/Backend.qml` 472 to 474, `ui/Theme.qml` 434 to 439, `ui/js/Keymap.js` 355 to 363 (generated), `ui/js/Menu.js` 454 to 457, `ui/js/Focus.js` 435 to 437, `ui/js/Ops.js` 426 to 428, `src/backend/copyfile.rs` 730 to 733, `src/backend/undo.rs` 606 to 608, `src/uischema.rs` 499 to 500, and for the remote `settags` worker and the fsinfo probe test `src/backend/run.rs` 718 (ceiling 719) to 724, `src/backend/opsdispatch.rs` 2204 to 2209 and `src/backend/opsreq.rs` 560 to 561; `src/backend/redo.rs` 398 to 399 and `src/backend/undocodec.rs` 398 to 400 stay inside the 400 hard cap, so they take no row, and `ui/ColumnPane.qml` has no net change. Every decision lives in new files that load only on first tag use: `ui/js/Tags.js` 118, `ui/TagState.qml` 137, `ui/TagSlot.qml` 52, `ui/TagMenuMark.qml` 61, `ui/TagRailSection.qml` 68, `src/backend/tags.rs` 376, `src/backend/tagsreq.rs` 197 with its tests in `src/backend/tagsreq_tests.rs` 368, `src/backend/tagsundo.rs` 107 and `src/backend/run_tags_tests.rs` 43, and the palette lives in `ui/js/Contrast.js` 102 to 157 because Theme already imports it, so no startup file gains an import and no object is built before first use: `tests/startup-objects.qml` counts 622 against its `startupObjectLimit` of 622, the count int carries since the spinner hold (`afee13c3`), and lazy-objects passes. `src/backend/rowguard.rs` guards 7 commands, the shipped 6 plus settags, because tags ride the rows reply and the one tags read, `tagstates`, acts on no file, and v0.3.8 ships no mergecollisions request for the old unit's extra name. `tests/js/settings.js` 352 to 354 for the Tags switch count and its board-row pin.

pickhunt 2026-10-06 moves one ceiling, re-derived with `wc -l`: `tests/picker-hunt.qml` 445 to 449 for the claim-first stage guard, its settle restamp and the marked-file length guard.

N03 2026-10-06 records `src/gvfsprefetch_tests.rs` at 411, re-derived with `wc -l`: the claim checks that every adopted, refused or failed prefetch leaves an empty claim, and the FIFO check that a claim which is not a regular file is never opened for write, so the first GVFS scan cannot block on it.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `src/gvfsprefetch_tests.rs` 411 to 416 for the FIFO check's held non-blocking reader, which sees POLLHUP once any writer has opened and closed the claim, so the check fails when the regular-file guard before the write-open is gone.

unmount-r2 2026-10-06 moves ceilings, each re-derived with `wc -l`: `src/backend/fsinforeq.rs` 407 to 429 for `answer` carrying the system flag (`system_mount_for_dev` on the listing's own device, one `dev_of` stat beside the existing statfs, the slow branches answering false) and one test pinning a link into a data volume; `ui/DeviceMounts.qml` 496 to 508 for `releasing` (the synchronous `_unmounting` flag with its end on the Process change signal), the busy sentence with its `quiesce` first and the two eject sentences moved into the shared table; `ui/Pane.qml` 1043 to 1045 and `ui/PaneWire.qml` 586 to 587 for the pane's `systemVolume` fact; `ui/Sidebar.qml` 669 to 670 for its `releasing` forward; `tests/js/nav.js` 362 to 365 for the reset check; `ui/js/Devices.js` 366 to 365 for the dropped `unmounted` parameter; and `tests/js/rail.js` newly recorded at 307 for the release-resolution checks that replace the row-reading ones (the cloud, FUSE, link, Recent and `$$` label cases), beside the fixture they share.

kmount 2026-10-06 moves four ceilings, each re-derived with `wc -l`: `tests/js/mounts.js` 262 to 326 for the issue #257 kernel join pins (the gio-plus-mountinfo rows, the Open-plus-Unmount menu, the fstype mark split and the holding, key and fstype-equality checks, one subject with the rail rows they pin, recorded rather than split); `ui/js/Mounts.js` 271 to 312 for `kernelShares` beside `parseMounts`, the one rail-row parser for kernel mounts, recorded rather than splitting gio's own inventory across two modules; `ui/NetworkMounts.qml` 849 to 863 for the gio-joined kernel share rows replacing the mountinfo-only rows, the straight-to-path open and the mountinfo-text seam the suite rebuilds through; `ui/Sidebar.qml` 670 to 675 for the rename guard a kernel row owes because no saved place exists to rename.

kmount-r2 2026-10-06 corrects the source and moves two ceilings, each re-derived with `wc -l`: `tests/js/rail.js` 307 to 319 for the restored mountinfo-row pins beside the mark-split pins, and `ui/NetworkMounts.qml` 863 to 869 for lending gio names and release spellings to the mountinfo rows instead of sourcing rows from gio. `ui/js/Mounts.js` keeps its recorded 312 with `gioKernelMounts` in place of the deleted `kernelShares`, and `tests/js/mounts.js` keeps 326 with the enrichment pins in place of the join pins.

kmount-r3 2026-10-06 moves two ceilings, each re-derived with `wc -l`: `tests/js/rail.js` 319 to 323 for the smb2 classifier pins and the gvfsd-fuse no-row pin, and `ui/NetworkMounts.qml` 869 to 873 for the fusermount3 release branch. `tests/js/mounts.js` keeps 326 with the rclone row pins inside it, and `src/backend/netfs.rs` keeps 52 lines inside both budgets with the smb2 row the parity test holds against the JS list.

kmount-r4 2026-10-06 moves one ceiling, re-derived with `wc -l`: `tests/js/rail.js` 323 to 325 for the protondrive-local pin beside the in-home share-row pins. `ui/NetworkMounts.qml` keeps its recorded 873 with the home argument gone from the kernel rows, and `ui/js/Cloud.js` keeps 100 lines inside the soft budget with the network skip and the comment cuts the lint gate asked for.

kmount-r5 2026-10-06 moves one ceiling, re-derived with `wc -l`: `tests/js/rail.js` 325 to 329 for the in-home protondrive share-row pins. `src/backend/netfs.rs` keeps 52 lines with protondrive back in the shared list, and `ui/js/Cloud.js` keeps 100 lines with the matching sample comments.

ip257p 2026-10-12 proves the #257 ship conditions without new ceilings: `tests/network-kernel-mounts.sh` runs the rail under `strace` and fails on any syscall naming an idle systemd automount (an autofs line draws no row and is never opened or stat'ed), with a sed mutant that opens it and must go red, `tests/js/mounts.js` keeps 327 with the stacked autofs-plus-nfs4 pin, and `tools/flea-share-route` times one share through its kernel path and its GVFS path in fresh Flea launches on minipc (`--dry-run` proves the script on stubs).

2026-10-08 drops one ceiling, re-derived with `wc -l`: `src/backend/fsinforeq.rs` 429 to 149, under the cap, because the system flag and the share probe meet with the tests in `src/backend/fsinforeq_tests.rs`, which ends at 354 with the system-volume test.

backfix 2026-10-06 moves four ceilings, re-derived with `wc -l`: `src/backend/watch.rs` 533 to 535 for `set_incoming` storing the mount the list worker computed and its commit pin, `src/backend/iomount.rs` 606 to 622 for the worker computing that mount into `ListOut.watch_mount` and its `list_dir` pin, `src/backend/undoshare.rs` 403 to 413 for the bounded nonblocking journal read and the regular-file refusal, `src/backend/undoshare_tests.rs` 533 to 553 for the FIFO and oversize pins.

gridown 2026-10-06 moves two ceilings, re-derived with `wc -l`: `ui/GridArea.qml` 420 to 423 for `cursorView()` giving the cursor reveal and the current index one shared row, and the one-line note on why the reveal runs a loop turn after `currentIndexChanged`; and `tests/rename-grid-bottom.qml` 424 to 425 for the stub pane's `cursorSeq`, the member `ui/Pane.qml` declares beside `cursorIndex`.

rgbfix 2026-10-10 moves one ceiling, re-derived with `wc -l`: `tests/rename-grid-bottom.qml` 425 to 432 for the stub pane's `filterTyping`, `searchMode` and `swap`, which GridArea and GridTile now read, with their one-line note, and the two steps that move Grid's current index off the edited tile so the scroll can pool it.

gridpool 2026-10-10 moves two ceilings, re-derived with `wc -l`: `ui/GridArea.qml` 429 to 431 for `placeCursor`, which places the cursor from StableModel's `resized` instead of from `countChanged` inside the model's own layout, with its one-line note; and `tests/rename-grid-bottom.qml` 432 to 438 for the `tiles()` helper and the two checks that showing a hidden Grid builds only the tiles its layouts hold and that only a laid-out tile builds the renaming row's editor.

gridreuse 2026-10-10 moves one ceiling, re-derived with `wc -l`: `tests/rename-grid-bottom.js` 305 to 344 for the `reuse` case and the `count` case's hook (the case itself lives in `tests/rename-grid-count.js`), which pools the editing Grid tile and hands it back to its own row and to another row, and checks that one laid-out tile keeps the owning editor with its draft, selection and caret.

rev1 2026-10-12 sets two ceilings, re-derived with `wc -l` on the merged files: `tests/rename-grid-bottom.js` 344 to 350 for the same-row `reuse` next-turn focus, draft and caret checks (13 checks, 157 prior), and a new `tests/js/runfile.js` ceiling at 305 (the file had no row and ran at 291 over the soft budget) for the three Run and Open as text checks past a waiting listing, with a text lane record of its own that pins Open as text to the window's run lane.

navwait 2026-10-06 moves six ceilings, re-derived with `wc -l`: `ui/js/Nav.js` 308 to 309 for `loading`, the guard that lets a waiting pane's routes through; `ui/Pane.qml` 1043 to 1044 for the clear in `openWithoutHistory`; `ui/ContextMenu.qml` 739 to 741 for the block that keeps a lone flyout's highlight on a provider refresh; `ui/js/Tabs.js` 719 to 722 for the `Nav` import and the two comments on the waiting-pane re-lists in `apply` and `openNew`; `tests/js/nav.js` 362 to 428 for the waiting-pane route cases, the `openWithoutHistory` pin and the first-listing retry cases; `tests/js/menu.js` 515 to 530 for the lone-flyout refresh pin.

2026-10-08 moves two ceilings, re-derived with `wc -l`: `src/backend/watch.rs` 535 to 551 for `begin` letting a pending watch go before it arms the next and the test that a second `begin` of one folder keeps the watch it arms, and `tests/js/nav.js` 428 to 436 for running `ui/Pane.qml` `openWithoutHistory` as written on a waiting pane, where a navigation lets the wait go and an in-place re-list keeps it.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `ui/Pane.qml` 1044 to 1045 for the one-line comment beside the wait clear in `openWithoutHistory`, so no two comments stack above the function.

pickpath 2026-10-06 moves two ceilings, re-derived with `wc -l`: `ui/PickerWindow.qml` 779 to 786 for the typed-path probe (one property), `openPathBar` and the `listing` and `backend` handed to `PickerChrome`, and `ui/ChromeBar.qml` 472 to none, because its typed half now lives once in `ui/PathEntry.qml` and the bar is 324 lines, under the hard cap. Global limits and all checks remain intact.

pickread 2026-10-09 moves two ceilings, re-derived with `wc -l`: `ui/PickerWindow.qml` 786 to 787 for the `pathBarOpen` seam the visual lane reads while the path field shows, and `tests/button-members.qml` recorded at 402 for its `showHidden` and `listingFailed` stubs. Global limits and all checks remain intact.

Issue #237 moves five ceilings, each re-derived with `wc -l`: `ui/ChromeBar.qml` 472 to 473 and `ui/Pane.qml` 1043 to 1045 for carrying one display alias into the single- and dual-pane breadcrumb builders, `ui/Ipc.qml` 885 to 887 (on top of the glass reader) for reading both rendered strips, `ui/WindowBody.qml` 651 to 653 for the current pane alias and the saved-favourites input to the window-long network service, and `ui/NetworkMounts.qml` 849 to 880 for remembering a resolved GVFS root under its saved name, relabelling it only from persisted GTK bookmarks or Flea favourites, and capturing that identity and pane origin before an asynchronous bridge wait can admit another request. The decision and path-boundary rules stay in `ui/js/Crumbs.js` at 177, inside both budgets; `ui/PickerPlaces.qml` stays inside both at 198 for handing the same favourites to its service. The files over cap keep their existing jobs: splitting the one-property breadcrumb wire would add a state boundary, while the alias belongs beside the URI-to-local-path resolution whose asynchronous outcomes `NetworkMounts` already owns. `tests/js/crumbs.js` pins a saved label against a live gio row carrying the same normalized key. `tests/network-open-share.sh` also runs `tests/network-alias.qml` (181 lines, inside both budgets): a real bridge's `test -d` waits at a fixture barrier while a second open replaces pending request state, then a real gio-listing refresh supplies conflicting live labels, and favourite and GTK renames update the same bindings the panes read, a bridge wait that fails stores no alias, and the smb repair and picked arms each remember theirs. Isolated mutations restoring gio-label overwrites and pending-state reads in `onReady`, writing the alias before the bridge check lands, or dropping the repair or picked arm's alias write each fail their respective assertion. `tests/ui.sh network` adds the collision through the window with a saved label unlike both the host and gio's name; that graphical case remains unrun here because `omarchy-drive` is unavailable.

webdav 2026-10-06 moves one ceiling, re-derived with `wc -l`: `ui/NetworkMounts.qml` 880 to 885 for holding a bridge wait's label and URI by path and writing the alias only when its check lands, so a failed wait stores none.

mdrefs moves one ceiling, re-derived with `wc -l`: `tests/js/mdstructure.js` 626 to 655 for the container definition, container title across quote and list frames, title-keeps-its-quote and multi-line full reference checks.

Issue #255 moves two ceilings, each re-derived with `wc -l`: `shelf/Model.js` 669 to 683 for `railStrip` (the rail strip the card mask cuts, right at screenW - w, left at 0, bottom centred, else none), and `shelf/Panel.qml` 430 to 442 for `railCut` and the mask `Region` it subtracts with; `tests/js/shelfmodel.js` 277 to 286 stays under the hard cap for the strip pins, and `tests/probes/shelf-rail-drop.sh` carries the native drop proof.

2026-10-06 moves two ceilings, re-derived with `wc -l`: `src/backend/run.rs` 735 to 744 for the list arm landing an inline local list through finish with its fsinfo and poller steps beside the Event::List arm, both through one `land` helper, and `src/backend/iomount.rs` 606 to 608 for the mount table riding into list_dir as its eighth input with the one-line suppress its count names.

2026-10-09 moves two ceilings, re-derived with `wc -l`: `src/backend/run.rs` 744 to 758 for `dispatch`, the one function the loop hands every event to, lifted out of `run()` so `src/backend/run_gate_tests.rs` (155 lines, inside the soft budget) drives the gated arms the loop runs, and `src/backend/iomount.rs` 608 to 604 because its two dead-worker tests call the test-only `src/backend/quietpanic.rs` (17 lines) instead of swapping the process-wide panic hook and back.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `shelf/Panel.qml` 442 to 443, where the rail cut recorded under Issue #255 (430 to 442) and the Qt 6.12 palette import (430 to 431) land in the same file.

2026-10-08 moves one ceiling, re-derived with `wc -l`: `ui/WindowBody.qml` 657 to 659 for the current pane alias and the saved-favourites input beside the IPC seam's Loader.

2026-10-07 moves one ceiling, re-derived with wc -l: `src/tui/model.rs` 1258 to 1261 for the held-frame flag the key gates read beside a listing still out.

2026-10-06 moves one ceiling, re-derived with `wc -l`: `src/backend/run.rs` 719 to 844 for the live search session (the open, query and close arms with the empty-query folder answer, the burst collapse, the walk-landed and own-write patch hooks, and the session close on list, sort and old search). The session itself is the new `src/backend/searchsession.rs` at 344, its arena walk at `src/backend/searchindex.rs` 391, its wire answers in `src/backend/searchreq.rs` at 266, and its wire tests in the new `src/backend/run_session_tests.rs` at 163, each inside its budget.

2026-10-06, for the search index patches, moves four ceilings, each re-derived with `wc -l`: `src/backend/run.rs` 844 to 858 for the sync rename, mkdir, newfile and undo patch arms; `src/backend/opsdispatch.rs` 2204 to 2243 for the landed-path returns on rename, mkdir, newfile and undo plus the redo touched snapshot; `src/backend/undo.rs` 606 to 639 for the reversal path record with its take and the shared redo touch; `src/backend/undoshare.rs` 403 to 405 for the shared redo touch. The compact arena is the rewritten `src/backend/searchindex.rs` at 281 with its walk in the new `src/backend/searchwalk.rs` at 206, the packed scorer in `src/backend/fuzzy.rs` at 388, each inside its budget.

2026-10-06, for the live search requests, moves three ceilings, each re-derived with `wc -l`: `ui/Pane.qml` 1043 to 1052 for the searchGen prop, the searchBase listing base, the stopwatch stamps and the strip note and way-out bindings; `ui/Backend.qml` 472 to 479 for the searchopen, searchquery, searchclose and searchCancel requests with the generation and walking reply fields; `tests/js/focus.js` 745 to 761 for the session close and re-list pins with the stub session members. The swap's live-answer hold is `ui/js/Swap.js` keepLive with the cursor file kept by `ui/js/Search.js` keptIndex; `ui/js/Focus.js` 435 to 441 for the typing cursor dispatch through the one route with the grid arrow first; `ui/Ipc.qml` 883 to 886 for the searchStamps stopwatch reader; `ui/js/Ops.js` 426 to 427, `ui/js/Drag.js` 342 to 343 and `ui/ColumnsArea.qml` 491 to 492 for the listing-base joins; `tests/js/tap.js` 333 to 337 and `tests/js/tabs.js` 686 to 697 for the standing-query pins. Round 3's backend moves four ceilings, each re-derived with `wc -l`: `src/backend/run.rs` 858 to 904 for the session cancel arm, the empty-query landing line, the folder-count note and the session gen window; `src/backend/proto.rs` 378 to 408 for the listed and rows gen lines with the cancelled terminal line; `src/backend/searchsession.rs` enters the tool's list at 436, over the 400 hard cap and recorded rather than split, for the cancel re-answer, the empty landing line, the probes-plumbed constructor and the per-walk hold seam; `src/backend/undo.rs` reads 638, the true number at c26f4c3c.

2026-10-06 splits `src/backend/searchsession.rs` at the reviewer's seam, each re-derived with `wc -l`: `Answer` and `Cancelled` move to `src/backend/searchreq.rs` 286 to 309, which already owns every other session wire line, and the walk-thread lifecycle (the spawn body of open_async_inner, poll_walked, cancel_walk, close, join_walk, the WalkProbes plumbing) moves to `src/backend/searchwalk.rs` 206 to 344, which already owns fill, walk and probes; the Session left behind is the index plus the standing query and gens at 288. All three sit under the 400 hard cap, so the 436 row leaves the tool with no new row. The move costs three visibility bumps and no behaviour: `answer`, `open_async_inner` and `join_walk` go `pub(crate)` for the cross-module calls, and the Session fields `open_async_inner` constructs and the lifecycle reads go `pub(crate)` with it. `cargo test search` counts 37 passed before and after. `ui/PaneMenuActions.qml` 467 to 468, re-derived with `wc -l`, for the Search import the scope-relative joins read.

2026-10-06, for the filter stamps, moves three ceilings, each re-derived with `wc -l`: `ui/js/Filter.js` 257 to 259 for the filter stopwatch stamps in apply (keyAt on a changed query, narrowedAt on a non-empty one), `ui/Pane.qml` 1043 to 1046 for the two stamp properties with their comment, and `ui/Ipc.qml` 883 to 887 for the filterStamps reporter with its comment. Its round 5 moves `ui/ColumnsArea.qml` 491 to 492 for the Filter import, so a filter that hides the cursor row hides the third column it drives.

2026-10-06 joins the live search and the filter stamps, each re-derived with `wc -l` after the merge: `ui/Ipc.qml` 890 and `ui/Pane.qml` 1055 carry both stopwatches (searchStamps and filterStamps with their stamp properties), `ui/js/Filter.js` 259, `ui/js/Focus.js` 438, and `ui/ColumnsArea.qml` 493 for the live search's listing-base joins beside the filter's Filter import.

2026-10-07 moves one ceiling, re-derived with `wc -l`: `ui/Theme.qml` 433 to 435 for the shared `searchNameShare` token Row and ColumnRow read.

2026-10-07 moves three ceilings, re-derived with `wc -l`: `ui/ColumnPane.qml` 400 to 403 and `ui/ColumnsArea.qml` 493 to 509, for the drag a peek column's row starts: each peek column carries its directory, device and writability; `ui/Ipc.qml` 890 to 892 for `columnChildRowName` and `columnActiveRect`, which the native case reads to find each child row by name and the active column's floor.

2026-10-07 moves one ceiling, re-derived with `wc -l`: `tests/columnsfilter.qml` 400 to 405 for the Columns name ink check, which runs last under a coloured theme because the sandbox accent equals its foreground.

2026-10-07 moves four ceilings, re-derived with `wc -l`: `src/backend/run_session_tests.rs` 529 to 533 for the wire undo, window-first and folder-gen tests, `src/backend/undo.rs` 638 to 639 for clearing the touched paths when a redo starts, and `src/backend/run.rs` 995 to 993 and `src/backend/opsdispatch.rs` 2243 to 2238 because one-line comments and a single undo answer shrank them while the folder answer took a small adopt mode enum; the search records above stop short of the tool, which already carried `src/backend/run.rs` 995 for the first-window ranking and the cancel arm, `src/backend/run_session_tests.rs` 529 for the wire tests those added (163 at the first record), `ui/List.qml` 438 and `ui/Row.qml` 486 for the match marks and the answered query, `ui/Pane.qml` 1057, `ui/js/Nav.js` 311 and `tests/search-live.qml` 422 for the one-frame exit and its blank-frame counts, and `ui/js/Search.js` 337, over the 300 cap and recorded, for the live results, the landed gen and the one-frame exit.

2026-10-07 moves four ceilings, re-derived with `wc -l`: `ui/js/Search.js` 337 to 350 for the walk from Recent that asks the folder's own rows and for `nothingMatches`, the empty-state sentence filled from the answered query; `ui/Pane.qml` 1057 to 1058 for `searchOpenedGen`, the gen a session opened at, so a closed session's late line never lands on the next; `tests/js/columns.js` 666 to 677 for the failed-listing checks after a search and after an Esc relist; `ui/Backend.qml` 479 to 478 after the session comment folds to one line.

2026-10-07 moves three ceilings, re-derived with `wc -l`, for a column that draws its folder's remembered order: `src/backend/proto.rs` 408 to 411 and `src/backend/run.rs` 995 to 1000 carry the peek's `by` and `desc` into `peek::Order` and refuse a key the wire never defined with the sort's error line; `ui/Backend.qml` 479 to 480 sends `FolderSorts.peekOrder`.

2026-10-07 moves two ceilings, re-derived with `wc -l`, for a column held under an order its folder has since left, which asks again under the new order and drops a reply sorted under the old one while its held rows stay drawn: `ui/ColumnsArea.qml` 509 to 527 for that check, and `tests/js/columns.js` 666 to 676 for the order tag and its ask keys.

The stable row model merge moves one ceiling, re-derived with `wc -l`: `tests/js/tap.js` 384 to 388, because the search stage's tap checks and the moved-row tap checks both land in it.

stablemodel moves three ceilings, each re-derived with `wc -l`: `ui/GridArea.qml` 420 to 422 for the cursor tile written from `cursorView` instead of a `currentIndex` binding, which a count change drops as a reset does, and the one-line `ui/StableModel.qml` model that places the grid on its cursor through `resized`; `ui/List.qml` takes the `listingIndex >= 0` guard on `renaming` that `ui/GridArea.qml` already had, because a pooled row past a narrowed count reads row -1, `ui/ColumnPane.qml` changes its model line only, and `tests/staticgates-unqualified.tsv` moves the `ui/GridArea.qml` rows below it by those lines. `tests/js/tap.js` 333 to 384 for the five checks that a later tap split from its first by a re-list does nothing, in a list, on a Columns folder and in single-click mode, and that the same gesture's next two taps select and open the new row, and `tests/js/slowclick.js` 308 to 309 for the `rowFor` its pane stub now carries, which `Tap.gestureCount` reads.

2026-10-08 moves four ceilings, re-derived with `wc -l`: `src/backend/proto.rs` 408 to 409 for the `sizes` field a `searchquery` parses; `ui/Pane.qml` 1058 to 1060 for `sizeWish` and its comment, the count of leading result rows a live answer may carry folder sizes for; `src/backend/run.rs` 993 to 999 for keeping that count from every `searchquery`, the empty query included, and for the folder sizes the empty query's rows line carries; `src/backend/run_session_tests.rs` 533 to 537 for the wire check of those sizes.

2026-10-08 moves six ceilings, re-derived with `wc -l`: `ui/js/Search.js` 350 to 356 for the Recent base the history rows keep until the folder's answer lands and `owesRelist`, the re-list rule `abort` and a tab switch share; `ui/js/Focus.js` 438 to 441 for the query line's listing and exit hold and its Quick Look and share listing guard; `ui/Row.qml` 486 to 487 for the hidden name that builds no mark while the row locates; `tests/js/tabs.js` 697 to 710 for the emptied-query switch checks; `ui/js/Tabs.js` 719 to 716, its real count; `tests/js/search.js` enters the tool at 309, over the 300 JS cap and recorded rather than split, for the drag source and drop checks beside the session checks they join.

2026-10-07 moves one ceiling, re-derived with `wc -l`: `ui/ColumnsArea.qml` 527 to 534 for `moveThird` deferring the binding pass in which `Filter.apply` has written a query but not yet moved the cursor that query hid, and `settleThird`, which lands that pass one event later when nothing moves the cursor (`tests/columnsfilter-edge.qml`).

prevstate 2026-10-06 moves two ceilings, re-derived with `wc -l`: `ui/PreviewMarkdown.qml` 623 to 624 for the path handler's one call that forgets the old document's table places, and `tests/markdown-preview-state.qml` 469 to 471 for the stub that counts that call and the check that pins it.

fence14 2026-10-06 moves one ceiling, re-derived with `wc -l`: `ui/Ipc.qml` 883 to 884 for the read-only `previewBlockKinds` reader that `ui:cap_markdown_fences14` logs from.

mdql 2026-10-06 moves one ceiling, re-derived with `wc -l`: `ui/PreviewMarkdown.qml` 624 to 625 (623 to 624 alone, prevstate's line above it) for the `onOriginYChanged` handler that makes a re-estimate of the unbuilt blocks move the end-follow the way a height change does.

decode 2026-10-06 moves one ceiling, re-derived with `wc -l`: `tests/preview-decode.qml` 507 to 517 for the held phases' check that the interim is loading and the final not yet requested as `open` returns, and the fresh `close()` with the stub's `listArea` it needs.

The int d79462fc merge re-derives one ceiling with `wc -l`: `tests/markdown-preview-state.qml` 474, the base's 469 plus
this batch's three new lines and int's two (prevstate's 469 to 471 above). `ui/js/MdInline.js` is 154,
under both JS budgets, so int's recorded exception at 295 is removed. Batch 4's de-slop review also moved
`tests/js/previewswap.js` 460 to 461, re-derived with `wc -l`, for the follow pin's `followSettle.running` term.

The thumbreq race fix moves two ceilings, each re-derived with `wc -l`: `src/backend/thumbs.rs` 460 to 466 for the test-only `Pool::idle`, a pool that starts no worker, and `src/backend/thumbreq.rs` 418 to 417 because its harness builds that pool instead of a one-worker one. `a_symlink_row_keys_the_cache_on_its_target_mtime` read the queue back through `cancel_all`, and the harness's worker popped the job first in 2 of 5 runs.

pool moves two ceilings, each re-derived with `wc -l`: `ui/GridArea.qml` 422 to 427 and `ui/List.qml` 436 to 441 (its ceiling was 437) for each delegate's `live` park gate, its `onPooled`/`onReused` handlers and the parked read-backs; `ui/ColumnPane.qml` 399 to 400, `ui/ColumnRow.qml` 264 to 269 and `ui/StableModel.qml` 48 to 59 (`drainHidden` and its `visibleChanged` connection) stay inside their budgets, and the new `tests/poolpark.qml` is 375 over the soft budget and under the hard cap with `tests/poolpark.sh` at 50.

qlatomic moves one ceiling, re-derived with `wc -l`: `ui/Preview.qml` 669 to 720 for holding the card and dim until the open's content can draw (`revealed`, `landed`, the `revealCap` single-shot at `PreviewSwap.capMs`, the `lookEmptyFrames` counter on `afterAnimating` and its `openState` reader), with `ui/IpcPreviewState.qml` inside its budget for the closed overlay's `openState`.

The qlatomic note round moves two ceilings, each re-derived with `wc -l`: `ui/Preview.qml` 720 to 735 for the hold's early reveal (the readonly `revealed`, `revealedEarly`, `unrevealed`, `loadingEarly` and `revealNow`), the cap armed in `load()` after `show()`, the shared `fade` that lets a reopen cut the close fade, and the `holdShield` that takes a press or the wheel during the hold; `tests/js/previewswap.js` 460 to 462 for the source check that a move during the hold takes no picture.

The qlab round moves two ceilings, each re-derived with `wc -l`: `ui/Preview.qml` 735 to 737 for the reveal that waits out `followSettle` and the `followSettle` rerun of `revealIfReady` once it stops; `tests/preview-settle-live.qml` 457 to 532 (one line for the poll's `landed` term, then the rest) for the live burst inside Quick Look's open hold that comes back to the open's file, which must land nothing while the settle runs and land once it stops, well before a lengthened cap. `tests/js/previewswap.js` stays at 462, since that live check replaces the source check that a settling move lands nothing.

The Quick Look follow-at-rest round moves `tests/preview-settle-live.qml` 584 to 603, re-derived with `wc -l`, for the starved-repeat check that reads the `followSettle` timer by its object name after each press and the reopen stage that waits out the settle before its held move. `ui/Preview.qml` makes room for the rest timer by moving the whole archive tile into `ui/QuickLookArchive.qml` (38 lines), so its own ceiling does not move.

2026-10-08 moves one ceiling, re-derived with `wc -l`: `ui/js/MdHtml.js` 300 to 307 for the count of HTML links wearing the ink (`inked.open`), so an `</a>` takes off only ink its own opener put on.

The CPU-only skip moves one ceiling, re-derived with `wc -l`: `src/vulkan.rs` 747 to 751 for the test's early return when every Vulkan device is a CPU device, the shape a VM's virtual VGA beside lavapipe reports.

The Qt 6.12 wheel rule moves four ceilings, each re-derived with `wc -l`: `ui/GridArea.qml` 420 to 421 for the `ui/js/Scroll.js` import and the phase read its zoom wheel hands `Scroll.zoomTravel`, `ui/FastScrollHandler.qml` 529 to 528, its menu step asking `Scroll.movesByPixels` in one line fewer, and `tests/touchpad.qml` 747 to 756 for the case that drives the real list handler with Qt 6.12's notch (pixels 15 beside angle 120, no phase). `ui/js/Scroll.js` takes a recorded ceiling of 304, four over the JavaScript cap, for `movesByPixels` and `zoomTravel`, the one wheel rule every reader shares, kept beside the notch arithmetic it gates rather than split into a second module.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `tests/js/rail.js` 329 to 353 for the Ctrl+E checks that now take the system flag from the backend's own fsinfo line through `Messages.route` and the shipped `PaneWire.onFsInfo` body, with a late-line pin in place of the check that only restated the default.

The polish batch 4 merges with int re-derive seven conflicted ceilings with `wc -l` of the merged file: `ui/Theme.qml` 436, `ui/FastScrollHandler.qml` 474, `tests/js/previewswap.js` 461, `src/backend/dirsizeworker.rs` 573, `src/backend/trashbrowse.rs` 778, `src/backend/watch.rs` 526 and `src/backend/ops.rs` 423. Each is the de-slopped file with int's additions on top, so some sit below one parent's figure; FastScrollHandler's menu step takes int's `Scroll.movesByPixels` test with `MenuWheel.touchSteps`, which the batch kept when it folded the `pixelSteps` wrapper into it. The int 12d1af88 merge re-derives two more from the merged file: `ui/PreviewColumn.qml` 584 and `ui/TabBar.qml` 640, each int's background-opacity figure (585 and 642) less the lines the batch's de-slop removed.

Background-only opacity (`[flea] background-alpha`, see "Theme roles and sources") moves seven ceilings, each re-derived with `wc -l`: `ui/Pane.qml` 1043 to 1050 for the pane's own glass ground, `ui/TabBar.qml` 632 to 642 for the strip's ground split around the current tab's plate and its drag case, `ui/WindowBody.qml` 657 to 660 for the transparent body ground and the `Glass.launch()` call, `ui/Sidebar.qml` 669 to 670, `ui/ColumnsArea.qml` 493 to 494 (491 to 492 before r35-asks landed its two lines) and `ui/PreviewColumn.qml` 583 to 585 for one comment each beside a ground that changes on glass (and, for the preview column, the player's letterbox), and `ui/Ipc.qml` 883 to 885 for the seam's `glass` reader.

2026-10-09 moves two ceilings, re-derived with `wc -l`: `ui/GridArea.qml` 423 to 426 for the match query and arming each tile reads, the two `ui/List.qml` hands its rows, and `tests/rowcost.qml` 400 to 408 for the armed and marked tile counts, beside the locating row's on merge.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `tests/rowcost.qml` 408 to 416 where the search branch's filtered-run check meets the rewrapped caption mark checks in one file.

2026-10-09 records one test ceiling, re-derived with `wc -l`: `tests/gridmark.qml` at 419, over the 400 line cap, for the step that shows captions Qt lays out again, one elided and one wrapped, draw no mark box, after a same-step check that both drew one.

2026-10-09 moves three ceilings, re-derived with `wc -l`: `src/backend/iomount.rs` 606 to 608 for the `first_start` field `ListOut` carries and the lookup of a `list` request's `select` before the first window is statted, `src/backend/run.rs` 1004 to 1005 for that field in its remote-landing test's `ListOut`, and `tests/js/nav.js` 362 to 370 for the checks that a climb and a refresh name their row to select on the listing's own request.

2026-10-09 moves four ceilings, re-derived with `wc -l`, for the warm turn a search runs after its strip's first frame: `ui/Row.qml` 487 to 490 for `locateArmed`, which builds the location layout hidden; `ui/List.qml` 438 to 441 for passing it and for the model's `warm` and `warmRows`, each on a line of its own; `ui/GridArea.qml` 423 to 424 and `ui/ColumnPane.qml` 403 to 404 for the same two model properties on a second line.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `src/backend/run.rs` 1004 to 1009 for the loop's arm that answers a search query held past the listing swap's cap and the module line of the tests that drive that hold over the wire.

The stage3 merges (int 12d1af88, 927f4a20, 8b0647e9 and f641286e with the gridmark, escdeep, colhid, srch3 and gridtip branches) record the merged ceilings, re-derived with `wc -l` at the merge: `src/backend/run.rs` 1010, `src/backend/proto.rs` 412, `tests/js/columns.js` 687, `ui/ColumnPane.qml` 426 (424 until int f641286e brought gm/039p-265, whose Columns rename hands the keys back in two lines), `ui/ColumnsArea.qml` 537, `ui/GridArea.qml` 427, `ui/Ipc.qml` 895 (894 until the int d79462fc merge brought int's one added line), `ui/Pane.qml` 1067 and `ui/Theme.qml` 436.

A Shift range after a wheel scroll (issue 286) moves two ceilings, each re-derived with `wc -l`: `ui/Pane.qml` 1050 to
1052 for `cursorPulled`, the record `Filter.clampCursor` keeps of the row the cursor held before the wheel pulled it onto
the viewport, and `ui/js/Filter.js` 257 to 268 for that record and `pulledFrom`, which `ui/js/Marks.js` `latchAnchor`
reads so a Shift+click or Shift+J started right after the pull ranges from that row; any cursor move, selection change
or new listing since the pull makes the range start at the cursor again.

The Qt 6.12 menu rest rule moves two ceilings, each re-derived with `wc -l`: `ui/ConvertDialog.qml` 435 to 446 for the pointer point its format rows share (the property and its reason, the reset on open, the two row bindings) and the ground and card sink that report where the pointer is, and `ui/OpenWithDialog.qml` 608 to 613 for the same two reports. `ui/MenuRow.qml` (319) and `ui/ContextMenu.qml` (738) stay inside their limits.

2026-10-09 moves one ceiling, re-derived with `wc -l`: `tests/js/tap.js` 388 to 401 for the middle-column check that a file's taps are counted once, so the two taps after a swallowed one still open it.

2026-10-10 moves one ceiling, re-derived with `wc -l`: `ui/ColumnsArea.qml` 537 to 539 for re-moving the third column when the cursor row goes to none, or comes back, with the child path unchanged (a search answer with no rows leaves childPath empty, as a file row had it), so the column drops the file it showed and shows it again; `tests/columnsfilter-edge.qml` checks the drop in its zero-row stage and the return in the stage after it, inside both budgets.

tuimedia moves two ceilings, re-derived with `wc -l`: `src/tui/model.rs` 1247 to 1252 for the cursor row's media probe (the field with its line, its start value, its reset and the meta answer that fills it), and `src/tui/input.rs` 453 to 455 for kitty's shared memory reply (the field and one test line). The resting player stays in `src/tui/media.rs` and its poster in `src/tui/graphics.rs`, which grows from 155 to 274 for the video poster, the store-once placement and its base64 round trip with their tests, and mpv's process, arguments and output forwarder moved to the new `src/tui/mpv.rs` at 308; both are over the soft budget with a warning only and inside the hard cap.

The tuicombo merge with int d79462fc records two ceilings, each re-derived with `wc -l` at the merge: `src/tui/mod.rs` 416, over the 400 cap, where the run loop carries both the frame hold (381 on the branch) and the resting player, poster and media probe start (396 on int), and `src/tui/model.rs` 1266 for the held-frame flag beside the media probe field.

The TUI quit fix moves one ceiling, re-derived with `wc -l`: `src/tui/mod.rs` 416 to 418 for the two lines that rebind the model after the terminal, so the model and its player drop first on every exit and mpv's relay writes nothing after the restore (`tests/tui-quit-playing.sh`).

Mergespeed moves one ceiling, re-derived with `wc -l`: `src/backend/copyfile.rs` 730 to 745 for `SMALL_CHUNK`, the copy buffer a file below the 256 KiB chunk reads through (its own size, at least 8 KiB, so a tree of small files maps and unmaps no chunk per file), and the test-only record of every buffer's length that `src/backend/mergespeed_tests.rs` reads.

Archives040 moves eight recorded ceilings, each re-derived with `wc -l` after the advloop round 4 fixes: `src/backend/proto.rs` 378 to 387 for the password and encryptNames request fields; `ui/Backend.qml` 472 to 485 for the password compress and extract sends and the refusal to queue a password; `ui/ContextMenu.qml` 739 to 741 for the cursor name the disk-image rule reads; `ui/Pane.qml` 1043 to 1048 for the two card signals and the cursor name the disk-image rule reads; `ui/PaneWire.qml` 586 to 592 for the one doneAction call routing the encrypted and wrong-password cards over the archive and destination the done line names; `ui/WindowBody.qml` 651 to 674 for the property and builder that create the ArchiveCards host on first open, failing loud when it does not build, with two pane-signal routes and the `archiveCards` handle the capture reads; `ui/Ipc.qml` 883 to 899 for `archiveCardsState`, which a capture waits on instead of sleeping; `ui/js/Focus.js` 435 to 438 for the ArchiveOps import with the password leaf dispatch. `ui/js/Ops.js` is back at its 426 record after one commit at 428. The two password cards and their loaders live in the new `ui/ArchiveCards.qml` at 68 lines, `ui/ArchiveCompressDialog.qml` at 382 and `ui/ArchivePasswordDialog.qml` at 255 (both over the soft budget, a warning only, inside the hard cap); the dialog open, resolve and submit flows in the new `ui/js/ArchiveOps.js` at 44; the password checks in the new `tests/js/archives.js` at 117, the cards, the backend queue and the done line built from their real QML in the new `tests/js/archivecards.js` at 115 over `tests/js/archivefixture.js` at 55 and the stubs in `tests/js/archivestubs/`, with `tests/js/ops.js` and `tests/js/menu.js` kept at their 511 and 515 records; the key mark in `ui/js/Icons.js` at 202; `ui/js/Archive.js` takes the widened table and the card decisions at 176, `ui/js/Kinds.js` the Quick Look route at 103, `ui/js/Facts.js` stays at 298 under its 300 hard cap and `ui/js/Menu.js` takes the submenu row with no added line at 454. On the Rust side the password plumbing is the new `src/backend/archivepass.rs` at 218 lines with its tests in `src/backend/archivepass_tests.rs` at 353, the encryption probe the new `src/backend/archiveenc.rs` at 100 with `src/backend/archiveenc_tests.rs` at 57, the refusal the new `src/backend/archivefree.rs` at 118, the list-only start test the new `src/backend/archivestart_tests.rs` at 21, `src/backend/archiveops.rs` stands at 210 with its tests at 303, `src/backend/archivereq.rs` at 400 and `src/backend/archivework.rs` at 388, and `src/backend/archive.rs` gave its test module to `src/backend/archive_tests.rs` at 187 lines, keeping the widened reader at 244, rather than take an over-cap row; every one of those is inside its hard cap.

The int 12d1af88 merge into gm/039f-archives sets three ceilings, each re-derived with `wc -l` with both sides' lines together: `ui/Ipc.qml` at 901, `ui/Pane.qml` at 1055 and `ui/WindowBody.qml` at 683, the last carrying `archiveCards` into the test seam's deferred Loader.

Unlock (U039) moves six recorded ceilings, each re-derived with `wc -l` on this tree: `ui/js/Devices.js` 366 to 395 for the locked-container rows and the system-disk locked walk, `ui/DeviceMounts.qml` 496 to 516 for the unlock request signal, the locked glyph and fields, the activate branch, the unmounted device and the `lockCrypt` creation with its two calls, `ui/WindowBody.qml` 651 to 666 for the UnlockHost creation, its forward, the back-button guard, the FLEA_UNLOCK startup and the `unlockHost` handle the capture reads, `ui/Ipc.qml` 883 to 891 for `unlockState`, which a capture waits on instead of sleeping, `ui/Sidebar.qml` 669 to 674 for the unlock-request forward and the `pollDevices` an unlock calls so its row turns at once, and `ui/js/Menu.js` 454 to 457 for the Unlock rail row and its availability. The dialog's sentences, D-Bus parsers and the backing-container lookup live in `ui/js/Unlock.js` at 108 lines, imported only by lazily created unlock files and the suites; the lock leg lives in the new `ui/DeviceLock.qml` at 33 lines and the dialog host in the new `ui/UnlockHost.qml` at 116 lines, the dialog itself is the new `ui/UnlockDialog.qml` at 319 lines, each inside their budgets with no new startup import and no placeholder object; `src/unlock.rs` at 71 holds the mode's dispatch and exec beside `gui.rs`, which keeps its recorded 501, and the `--unlock` dispatch in `src/main.rs` (its module line, a comment and a three-line `if let`, 352 to 357) is counted in the mx2 record above; the card's header and scrim are the shared `ui/DialogHeader.qml` and `ui/DialogScrim.qml`. The U1 stdin proof is `tests/unlock-stdin.qml` at 286 with `tests/unlock-stdin.sh`, registered in `tests/run-all.sh` headless.

Unlock round 1 moves `src/gui.rs` 501 to 503 for the one `env_remove` of `FLEA_UNLOCK` in `qs_command` with its comment, and leaves `ui/DeviceMounts.qml` at 516 and `ui/js/Devices.js` at 395; `ui/UnlockDialog.qml` is now 320 lines, `ui/UnlockHost.qml` 116 and `src/unlock.rs` 92, all under the hard cap.

Unlock round 2 moves `ui/UnlockDialog.qml` 320 to 355 for the quiet late lock (the abandon stage a Cancelled unlock leaves, the resubmit guard, and the opened and quiet gates on the lock exit), `tests/unlock-stdin.qml` 286 to 397 for the cancelled-unlock phases with the go-flag stub arms (the attempt phases, the kill-and-reap teardown and the erase-once count poll), its pure field reader moved to `tests/unlock-stdin-find.js` at 16 so it keeps under the 400 hard cap with no row, `src/unlock.rs` 92 to 109 for the drop guard on the env override, and `tests/js/unlock.js` 127 to 129 for the attempt-counting eject stub; `tools/flea-file-budget` records the harness at its real count.

The int 12d1af88 merge into gm/039f-unlock sets three ceilings, each re-derived with `wc -l` with both sides' lines together: `ui/Ipc.qml` at 893, `ui/Sidebar.qml` at 675 and `ui/WindowBody.qml` at 675, the last carrying `unlockHost` into the test seam's deferred Loader.

The int 927f4a20 merge into gm/039f-unlock sets `src/gui.rs` at 505, re-derived with `wc -l`: int's 503 plus unlock's one `env_remove` of `FLEA_UNLOCK` in `qs_command` with its comment.

The several-items note check sets `tests/permissions-adv.qml` at 402, re-derived with `wc -l`: the 400 line cap plus the one-line check that the note holds one line at every TextSize stop and its comment.

RunFile ports the run card onto v0.3.8, each re-derived with `wc -l`: `ui/js/Menu.js` 454 to 460 for the two inventory rows and the file-only rule; `ui/PaneWire.qml` 586 to 589 for the raw ask line and the Open with path; `ui/Pane.qml` 1043 to 1066 for the window-routed ask and text lane, their loud refusal when no window hosts the pane, and Make executable and Open with acting on the row the card's path still names; `ui/Ipc.qml` 883 to 891 for `runCardState`, which a capture waits on instead of sleeping; `ui/js/Focus.js` 435 to 438 for the two run entrances; `ui/js/Nav.js` 306 to 321 for the one cursor guard `openableRow` that `openCursor` and `runCursor` both call, and the run entrance; `ui/WindowBody.qml` 651 to 658 for the once-per-window card host and lane. The bodies live in the runfile module: the classifier and the three CLI modes in the new `src/runfile.rs` at 359 with its tests in `src/runfile_tests.rs` at 201 and the dispatch in `src/main.rs` counted in the mx2 record above, the R3 identity in the new `src/runid.rs` at 78 and the R6 spawn hardening in `runfile.rs` nested `runharden.rs` at 41, the card's decisions in the new `ui/js/RunFile.js` at 131 and the card itself in the new `ui/RunCard.qml` at 252 with the window's one run lane, its header and scrim the shared `ui/DialogHeader.qml` and `ui/DialogScrim.qml`, each inside its budget; the lane moved out of the opener so startup objects stay at 618, and `RunFile.js` is imported only by the card, so the first frame compiles nothing new. The card's Make executable choice reuses the menu's permissions-batch path, so no second chmod lives here, and the handler-first AppImage default focuses the desktop's own handler. The unit's new pins live in the new `tests/js/runfile.js` at 271, over the soft budget with a warning only; five stale expectations in the shipped suites move one word each to the 51-row reality and add no lines.

The int 12d1af88 merge into gm/039f-runfile sets three ceilings, each re-derived with `wc -l` with both sides' lines together: `ui/Ipc.qml` at 893, `ui/Pane.qml` at 1073 and `ui/WindowBody.qml` at 667. The driver exclusion int added to every launcher now lives in `open::prepare`, which `terminal::detach` and the run card share.

The gm/039f-union1 union of #261, archives, unlock, runfile and dropmods on int d79462fc sets ten ceilings, each re-derived with `wc -l` with every member's lines together: `src/backend/opsreq.rs` at 610, `src/backend/proto.rs` at 392, `src/backend/run.rs` at 721 (the merge and FAT collision arms side by side), `ui/js/Focus.js` at 441 (the run card rows and the password compress row), `ui/Backend.qml` at 493, `ui/Ipc.qml` at 918, `ui/Pane.qml` at 1077, `ui/PaneWire.qml` at 601, `ui/WindowBody.qml` at 706 and `ui/js/Menu.js` at 462. `ui/UnlockHost.qml` drops its unused `Quickshell` import in the union, 116 to 115 lines, the one `unused-imports` finding the qmllint gate holds at 0.

The union's native run found four input paths the headless suites never drove. Shift+Tab reaches a Keys handler on Hyprland as Backtab or as Tab with Shift held, so `RunFile.moved` and `Collide.walk`, which the collision and FAT names cards now share, take the modifiers and treat both as back, as the picker and network forms already did. Backspace or Delete on a password field's held bullets (`DialogField.heldMask`, kept after a wrong archive password) is an edit and emits `edited`, so the error sentence goes with the bullets; `tests/button-heldmask.qml` (70 lines) proves it as button-system's fifth harness. `Ipc.controlState` reports `hovered` and `pressed`, which `tests/ui-captures-collide.sh` asserts before each hover and press shot. The union's captures move, park and steer the pointer only through `pointer_glide` in `tests/lib/pointer-glide.sh`, ydotool's uinput device, because Hyprland's cursor move sends Qt no pointer frame; it sends at least one motion even when the pointer is already there, and `tests/pointer-glide-proof.sh`, a headless suite of its own, pins it against a fake compositor.

The int c7e23485 merge into the gm/039f-union1 union re-derives its conflicted ceilings with `wc -l`; each file changed on one side only, so each keeps that side's figure: `ui/Backend.qml` 493, `ui/ChromeBar.qml` 475, `ui/ColumnsArea.qml` 496, `ui/ContextMenu.qml` 741 and `ui/Ipc.qml` 918 from the union, `ui/ColumnPane.qml` 407 and `ui/GridArea.qml` 433 from int.

The union2 adds bulk rename and tags to that union and moves these ceilings, each re-derived with `wc -l` with every member's lines together: `src/backend/copyfile.rs` 745 to 748, `src/backend/opsdispatch.rs` 2213 to 2223, `src/backend/opsreq.rs` 610 to 613, `src/backend/proto.rs` 392 to 409, `src/backend/run.rs` 721 to 728, `src/backend/undo.rs` 627 to 628, `src/uischema.rs` 501 to 502, `tests/js/menu.js` 515 to 517, `tests/js/ops.js` 511 to 514, `tests/js/settings.js` 352 to 354, `ui/Backend.qml` 493 to 506, `ui/ContextMenu.qml` 741 to 745, `ui/Ipc.qml` 918 to 927, `ui/Pane.qml` 1077 to 1111, `ui/PaneWire.qml` 601 to 604, `ui/Row.qml` 482 to 489, `ui/Sidebar.qml` 675 to 689, `ui/Theme.qml` 434 to 439, `ui/WindowBody.qml` 706 to 716, `ui/js/Focus.js` 441 to 443, `ui/js/Keymap.js` 355 to 363, `ui/js/Menu.js` 462 to 468, `ui/js/Nav.js` 321 to 320, `ui/js/Ops.js` 426 to 441. `src/backend/redo.rs` stays under the 400 cap by moving its inline tests to `src/backend/redo_tests.rs`, as `redo_birth_tests.rs` already sits. There `src/backend/rowguard.rs` guards 8 commands: the shipped 6, #261's `mergecollisions` and tags' `settags`. Cursor joins union2 after them and moves three more by `wc -l`: `tests/js/nav.js` 362 to 367, `ui/PaneWire.qml` 604 to 608 for the BackReturn import, the `onLocated` hand-off and the parked landing, and `ui/js/Nav.js` 320 to 314, a ratchet down.

The stablemodel pool line's merge of int re-derives two ceilings with `wc -l`: `ui/GridArea.qml` 428 (the pool's park gate on top of the Qt 6.12 wheel rule's 421) and `ui/ColumnPane.qml` 402 (the pool's delegate line on top of the rename focus return's 401).

cursormark moves three ceilings, each re-derived with `wc -l`: `ui/GridArea.qml` 427 to 432 and `ui/List.qml` 441 to 446 for the view's `CursorMark` and each delegate's `markRow` with its two `place` calls, in place of the cursor binding every live delegate re-ran on each key; `ui/ColumnPane.qml` 400 to 405 takes a row over the global QML cap for the same five lines in the column's own delegate. The new `ui/CursorMark.qml` is 41 lines, and `tests/cursormark.qml` is 343 over the soft budget and under the hard cap with `tests/cursormark.sh` at 60.

The stablemodel pool line's merge of cursormark re-derives two ceilings with `wc -l`: `ui/GridArea.qml` 433 (cursormark's five lines on top of the int merge's 428) and `ui/ColumnPane.qml` 407 (cursormark's five lines on top of the int merge's 402); `ui/List.qml` 446 is cursormark's own figure.

The gm/039x-s3union union's merge of int c7e23485 re-derives three ceilings with `wc -l`: `ui/GridArea.qml` 438 (the union's 431 with the cursor mark and the park reads, the park handlers now in `ui/GridTile.qml`), `ui/List.qml` 451 (the union's 441 with the cursor mark and the park reads) and `ui/ColumnPane.qml` 432 (the union's 426 with the cursor mark and the park reads, less the cursor binding). `ui/GridTile.qml` grows from 290 to 296 for the park flag it now owns, the held editor's row, `pooledRename` with the handler that clears the row, and `editing`, and `tests/rename-grid-owner.js` from 281 to 283, each under its hard cap.

The variadic `prctl` declarations move two ceilings, each re-derived with `wc -l`: `src/backend/localsend.rs` 405 to 406 and `src/backend/menu_registry.rs` 563 to 564, one `c_ulong` import each for the casts the variadic call needs, since an untyped literal passes as a 32-bit int.

The Columns prebuild moves one ceiling, re-derived with `wc -l`: `ui/ColumnPane.qml` 423 to 518 for the active column's parked-row driver, whose quiet 16 ms ticks build the rows the next landing adopts: the pool counters and the first-landing hold, the 16 ms Timer with its quiet test, start, tick, adoption and drop, the count, height and visibility hooks, and the delegate's parked branch. The new `tests/columnsprebuild.qml` is 317 lines, over the soft budget and under the hard cap, with `tests/columnsprebuild.sh` at 43.

The unfocused Dual selection and the rail's lit place move three ceilings, each re-derived with `wc -l`: `ui/Sidebar.qml` 693 to 729 for `litIndex`, `settleLit` with the pane signals it settles on, and a `lit` and a `cursor` binding on each row group in place of the one cursor binding; `tests/sidebar-flows.qml` 473 to 545 for the leg that navigates the real pane and reads which row draws the lit look and which the cursor frame; and `ui/js/Mounts.js` 298 to 303 for `inside`, the one prefix test `holding` and `Places.heldBy` both ask. `tests/startup-units.txt` keeps its units while its `bytes` line moves from 1596965 to 1602134, the sum the probe's tool takes over them with the new lines in `ui/Row.qml`, `ui/Sidebar.qml`, `ui/SidebarRow.qml`, `ui/js/Mounts.js`, `ui/js/Places.js` and `ui/js/RailKeys.js`.

The Dual Tab cycle, the bulk card column inset, the bulk rename menu label and the flasher fill move seven ceilings, each re-derived with `wc -l`: `ui/js/Focus.js` 449 to 463 for `dualStep` and its two stop names, `ui/Pane.qml` 1180 to 1181 for the `switchToRail` signal, `ui/WindowBody.qml` 739 to 745 for the `Focus` import, `switchToLeftRail` and its one `onSwitchToRail` call per pane, and the line that hands the left pane its list back when focus moves to the right, `ui/js/Menu.js` 475 to 480 for the count template and its `.arg` row, `tests/js/focus.js` 760 to 834 for the cycle pins over the three rail modes, from actions and from the three key events, and the two-pane window rig, `tests/js/keymap.js` 315 to 319 for the sheet wording pins, and `tests/js/menu.js` 553 to 559 for the count pins; `tests/dialog-board.qml` 399 and `ui/BulkRenameDialog.qml` 372 stay under the hard cap. Shift+Tab in a list is bound in `keys.toml` (`listing` joins the `focusPrevious` rows, labelled "focus back", and the `move` sheet group claims it), so no key is hand-coded in `ui/js/Focus.js`.

Three ceilings that earlier joins moved are recorded with their reasons, each from `wc -l`: `ui/js/Format.js` 299 to 305, a `known_over_cap` row past the 300 JS cap, because the one `Format.fill` replaced four copies of the filler and `RunFile.js` and `Tags.js` lost five lines each; `ui/Backend.qml` 550 to 552 for the `settagged` sample line (tags) and the `archive` failure kind (R4 minors), still 552 here; `ui/UnlockDialog.qml` 439 to 441 for the Cancel race fix (a refusal that leaves `_stage` alone, and closing stdin so `--key-file /dev/stdin` reads EOF), 441 here. The shared `Format.fill` takes `ui/js/Mounts.js` from 298 to 293 by deleting its forwarding `fill`; `ui/DeviceMounts.qml` stays at 528, because its `Format` import is paid for by the shorter comment.

The picker save line's whole-sentence templates and name joints move three ceilings, re-derived with `wc -l`: `ui/js/Picker.js` 328 to 335, for the two save templates and `jointName`, the sentences filling through the shared `Format.fill`; `tests/js/picker.js` 343 to 352 for the `Format` import and the two sentence pins; and `tests/picker-hunt.qml` 448 to 449 for the joint-free `plain` text its collision checks read.

The Tags flyout that stays open moves three ceilings, each re-derived with `wc -l`: `ui/ContextMenu.qml` 751 to 752, `ui/PaneMenuActions.qml` 490 to 491 and `ui/Pane.qml` 1180 to 1181, one comment line each for the Tags branch of `chooseSub`, the repeatable tag activation and the `tg`-blind held-rows identity.

The Empty Trash body and the Network password hint move four ceilings, each re-derived with `wc -l`: `ui/Ipc.qml` 966 to 967 for the confirmation body and the password hint readers, `ui/NetworkDialog.qml` 457 to 458 for its hint reader, `ui/NetworkForm.qml` 413 to 426 for the hint row and its property, and `tests/button-members.qml` 488 to 513 for the three hint checks.

The muted text lift and the menu cursor frame move two ceilings, each re-derived with `wc -l`: `ui/Theme.qml` 443 to 462 for the named text and frame contrast floors, the `mutedFrame`, `metadata`, `metadataFrame`, `mutedLit` and `errorLit` roles with their defaults, and the two lifts that derive them in `applyColors`; `tests/button-members.qml` 488 to 490 for the frame and ink readings it now takes apart. `ui/MenuRow.qml` stays over its soft budget and under the hard cap with the cursor row's own frame. `tests/startup-units.txt` keeps its 170 units while its `bytes` line moves from 1596965 to 1600322, the sum the probe's tool takes over them with the five Theme roles, the error inks lifted to the caption's ratio, the lit-row inks, the cursor frame and the wash's object name. The new `tests/theme-contrast.qml` is 152 lines and `tests/theme-contrast.sh` 92, both under the soft budget.

The Quick Look thumbnail ask (#263) moves four ceilings, each re-derived with `wc -l`: `ui/Preview.qml` 739 to 810 for the image pane's owed thumbnail (`thumbRow`, `thumbAsked`, `thumbRelist`, `imageUndecodable`, `thumbClear`, `thumbOwed`, `resolveThumbRow`, `settleThumb` and the pane's `thumbStateChanged` and `listInFlightChanged` handlers): an image-kind Quick Look opened with no thumbnail, whose final decode then fails, asks the backend once for that row's thumbnail (never cache-only, only where `thumbClear` holds, the one gate `maybePrefetch` shares: listing settled, class known, no `ExtThumbs.manualHold`, `Thumbs.allowed`) and keeps the loading state until the reply, which binds to the shown file's row only. A cache-only mark already on the row is waited on, never forgotten and re-asked: `ui/PaneWire.qml`'s miss path returns it to unasked and `settleThumb` then asks in full. A re-list that clears the map under the owed row is followed by one ask on the new listing, the shown file found by name with the cursor fallback as `resolveImageRow` does, and the sentence stands only on a refusal, a forgotten ask or a vanished file. `tests/preview-decode.qml` 649 to 903 for the legs that pin it (landed, refused, asked, forgot, relist, vanish, thumbnails off, manual hold, cursor move, drifted row, decodable image), whose `reply()` calls `ExtThumbs.thumbReply`, the one function `ui/PaneWire.qml` records a thumbed line with, and for the STL leg with no thumbnail. `ui/PreviewImage.qml` 141 to 146 and `tests/js/previewswap.js` 463 to 469: a 3D model (`Kinds.isModel`) is never handed to `Image`, which logged "Unsupported image format" on every open; on a row no thumbnailer serves (`row.t` false and none held) it takes the generic file pane (`Kinds.quickLookKind` answers `unsupported`), and on a served row it opens the image pane at once, asks for the thumbnail and draws the reply, whether or not the thumbnail exists yet.

The keyboard reach of the chrome bar, the tab strip and a rail row's eject mark moves eight ceilings, each re-derived with `wc -l`: `tests/js/keymap.js` 320, `ui/Ipc.qml` 967, `ui/Pane.qml` 1183, `ui/Sidebar.qml` 699, `ui/WindowBody.qml` 746, `ui/js/Focus.js` 471, `ui/js/Keymap.js` 368 (regenerated from `keys.toml`) and `ui/TabBar.qml` 673, for the stop state, the focus frames and the ring step. The stops' key handling lives in the new `ui/js/ChromeKeys.js`, below the soft budget. `tests/startup-units.txt` gains `js/ChromeKeys.js`, which `ui/js/Focus.js` imports, 171 units, while its `bytes` line moves from 1596965 to 1610091, the sum the probe's tool takes over them.

The join of that Tab ring with the Dual Tab walk keeps one ring in `ui/js/Focus.js`: the rail is the left pane's, so a step onto it from either Dual pane hands the keyboard to that pane through `switchToRail`, and the two lists, the rail, the bar and the strip are consecutive stops in Dual too. It re-derives three ceilings with `wc -l`: `ui/js/Focus.js` 476, `ui/js/Keymap.js` 365 and `ui/Sidebar.qml` 705, and moves the `bytes` line of `tests/startup-units.txt` to 1638469, the sum the probe's tool takes over its 174 units.

`WindowBody.focusPane` hands the pane the keyboard left its list back whichever side is taken, so a click on either pane never leaves the other holding a rail, bar or strip stop the ring would resume from; it moves two ceilings with `wc -l`, `ui/WindowBody.qml` 809 to 810 for the second pane's reset and `tests/js/focus.js` 834 to 837 for the Dual rig.

The refused-stop wording moves one ceiling, re-derived with `wc -l`: `src/backend/menu_registry.rs` 569 to 570 for the test-only `REFUSED_KILL` errno hook in `terminate`, which lets the wording test drive a refused stop through `Registry::cancel` without sending a signal.

The office preview queue records one ceiling, re-derived with `wc -l`: `src/backend/officepdf.rs` passes the 400-line cap at 404 for the newest started sequence that the end of a job does not clear, which drops a request older than it, running or already finished, instead of converting it after, rather than a body with the comment cut.

The code column reload guard records one ceiling, re-derived with `wc -l`: `tests/code-column.qml` crosses the hard cap at 411 for the listing guard check, which counts the code asks and queued loads made while the reload's listing is out, and the fixture restore that lets both harness runs share one fixture; recorded rather than split because both pin the same reload.

The AppImage icon route, merged from `gm/0310-pv-appi` onto the 0.3.11 stage, moves two ceilings, each re-derived with `wc -l` on the merged tree: `src/backend/thumbs.rs` 495 to 503 for the route dispatch in `run_one`, the `publish` split and the table argument that `record_failure` now takes, and `src/backend/thumbspec.rs` 410 to 426 for the internal AppImage spec, `is_runnable` and the `with_appimage_route` hook. `src/backend/appicon.rs` (373) and `src/backend/appicon_tests.rs` (398) stay under the hard cap.

The RAW eviction race pin moves one ceiling, re-derived with `wc -l`: `src/backend/rawpreview_tests.rs` 394 to 410 (new row) for the test that serves a copy between the scan and its removal.

The power-off fix moves two ceilings, each re-derived with `wc -l`: `ui/js/Devices.js` 391 to 397 for
`powerOffQueue` reading the last listing, hidden partitions included, and `tests/js/devices.js` 363 to 365 for its pins.
An unparsable listing falls back to the mounted volume rail rows on the same disk and says that once on stderr,
naming the disk and parse error; queue legs are deduplicated by
device path, so a dm node repeated under two partitions is unmounted once. These adversarial fixes move
`ui/js/Devices.js` 397 to 404 for the rail fallback and shared dedupe, and `tests/js/devices.js` 365 to 392 for the
unparsable, truncated and empty listing checks and the repeated dm node, each re-derived with `wc -l`.
`ui/DeviceMounts.qml` stays at 537, passing its rail entries beside the listing for that fallback.
The fallback warning moves `ui/js/Devices.js` 404 to 405 and its warning count, message and valid-listing checks
move `tests/js/devices.js` 392 to 405, each re-derived with `wc -l`; `tests/js.sh` checks each marked call's stderr.
Its one-line lsblk sample moves `tests/js/devices.js` 405 to 406, re-derived with `wc -l`.

The Markdown Source merge records these current counts and ceilings for Markdown Source and fence colours in `tools/flea-file-budget`, each re-derived with `wc -l`: `ui/PreviewColumn.qml` 553 for the backend binding beside its loader; `ui/PreviewMarkdown.qml` 668 for pane slots, shared fence reply routing, first-screen waits, Source wiring, refusal readiness and reader-state forwarding; `ui/Preview.qml` 1011 for the Markdown backend and wrap bindings; and `tests/preview-layout-loop.qml` 408 for per-line Source geometry checks. The same merge sets the current counts and ceilings for the Source wrap key: `ui/js/Focus.js` 492 for its Source-only dispatch guard and `tests/js/previewkeys.js` 320 for four preset checks and the wrap handler over every preview kind.

Source uses one `Flea.CodeLines`, built on the first active Source view, in `ui/MarkdownSource.qml` (155 lines). Fence colours use the shared code-run formatter in `ui/MarkdownBlockView.qml` (315 lines); a backend change resets the fence's request state and asks again. Only viewport fences hold the first screen, while cached fences still ask ahead. `ui/CodeLines.qml` (229 lines) calls its fresh/reset/ask path when the backend changes, dropping the disconnected backend's token and held rows before asking the new backend. Its plain fallback omits the terminal empty row, matching the engine. `ui/CodeRefusal.qml` (52 lines) shares Quick Look's refusal strings, mark and geometry with Source; `ui/PreviewText.qml` is 117 lines. These counts also come from `wc -l` and stay below the hard cap.

After the Markdown Source merge, the current count and ceiling of `tests/markdown-code.qml` are 477 lines, re-derived with `wc -l`, for real oversized, permission-denied and binary Source checks with visible text bounds, engine-reply and colour checks on every presented frame, per-slot ask evidence, and the named unknown-language reply delay with its reason. `tests/markdown-code-rebind.qml` (198 lines, from `wc -l`) keeps live fence and CodeLines views across two real backends, requires exactly one new-backend ask for CodeLines, drops the old backend's late reply despite colliding tokens, and checks that engine colours draw and release the first screen. The Source roundtrip proves the terminal newline byte and the absence of an extra row.

The gmfix rail and held-button repair moves three ceilings, re-derived with `wc -l`: `ui/Sidebar.qml` 713 to 721 for the single highlighted index and its separate current-place and visual bindings; `tests/sidebar-flows.qml` 687 to 691 for the fill, accent edge, Trash ink and unfocused recipe checks; and `tests/button-members.qml` 518 to 523 for the whole pixel press height, frame settling and save-review fixture. `tests/startup-units.txt` retains its 169 units and moves its bytes line from 1,628,263 to 1,629,710, the `wc -c` sum with the frame-only button animation and the rail highlight bindings and comments; no new first-frame unit is imported, and `startupObjectLimit` stays 583.

The 0.3.11 stage join of the rail highlight fix and Drag to Trash re-derives two ceilings with `wc -l` on the merged tree: `ui/Sidebar.qml` 721 to 716, because the Trash rows leave for `ui/RailTrashRow.qml`, which carries the rail's `highlighted` binding, and `tests/button-members.qml` 523 to 525 for both sides' checks. `tests/rail-highlight.qml` shows the Trash row and checks that the keyboard cursor on it draws the fill; `tests/sidebar-flows.sh` rejects a Trash row without that binding.

The 0.3.11 language-mark port re-derives three file ceilings with `wc -l`: `ui/Row.qml` 459 to 466 for the filename binding and demand-created Loader, `tests/rowcost.qml` 438 to 441 and `tests/columnscost.qml` 416 to 418 for the unchanged ordinary-row object census. `ui/LangMark.qml` (51 lines) retains the approved file page and filled logos; `ui/LangMarkLoader.qml` (25) supplies the existing glyph slot, ink and size without building on non-code rows. The first-frame unit pin adds `js/LangMarks.js` and sums its bytes with `wc -c`; the ordinary-window object ceiling stays 587 and its measured baseline stays 585.

Under the superseded default-OFF ruling, the langtoggle follow-up re-derived `src/uischema.rs` 570 to 590 for the then opt-in boolean and its type checks, `ui/Pane.qml` 1234 to 1235 for dispatch, `ui/ViewState.qml` 549 to 553 for shared state, `ui/ContextMenu.qml` 737 to 740 for the live menu context and open-menu label refresh, `ui/js/Menu.js` 503 to 513 for the row recipe, `ui/js/Settings.js` 475 to 476 for its checkbox, `tests/js/menu.js` 669 to 673 and `tests/js/settings.js` 394 to 397 for the matching row assertions. `tests/startup-units.txt` keeps the same 173 units and sets bytes to 1644259, summed with `wc -c`; the default-off code listing still builds 585 objects. No code was compressed to fit a ceiling.

The controller extension to the language-mark port uses the same demand-built mark in `ui/QuickLookBar.qml` (126 lines), following CodePreview and RenderedPreviews in the existing foreground slot. `tests/quicklook-code.qml` moves its recorded ceiling from 452 to 463, re-derived with `wc -l`, for the actual Rust mark, hidden kind glyph, ink and size checks and the native reader of drawn coloured text. The Markdown bar check reads both the approved page stroke and the original filled logo.

Before the default-ON ruling, the language-mark startup follow-up kept the filename map, 35-key list and demand-construction helper in `ui/js/LangMarks.js` (114 lines, 3,453 bytes). The unchanged SVG table and lookup move to `ui/js/LangMarkPaths.js` (47 lines, 108,011 bytes), imported in production only by the demand-created `ui/LangMark.qml`. The first-frame unit set remains 173 and its source byte pin is 1,643,188, adding 3,917 bytes over b8: the mapping unit plus 464 bytes in the existing row bindings. The startup gate explicitly refuses both language QML units and the path-data unit before its startup cut; the object census remains exactly 585 with zero language objects.

The default-ON language-mark ruling keeps the existing glyph slot and ink and respects a saved false. The first real default-ON startup census measured 600 objects, three LangMark and three LangMarkLoader objects, against 585 with explicit OFF. The unchanged two-object headroom puts the default ceiling at 602 and keeps explicit OFF at 587; both exact baselines are asserted. The measured default unit set is 176, adding LangMark.qml, LangMarkLoader.qml and js/LangMarkPaths.js to the prior 173; current source-byte sums are 1755027 ON and 1644293 OFF. The saved-OFF profile retains the same unit names and cold language units. File ceilings are re-derived with wc -l: src/uischema.rs 595, src/uistore.rs 568 and tests/js/settings.js 398 for missing/invalid fallback, actual pre-GUI settle and saved-false checks. No artwork, key or geometry changes.

The GPUI join and the fixes from its review record the ceilings its flea-gui units reached, each re-derived with `wc -l`: `crates/flea-gui/src/list.rs` 491 to 538 for the merged list surfaces, the visual probe call and the palette cache keyed on the theme it was read for; `crates/flea-gui/src/list/element.rs` 691 to 695 for the ROW_HEIGHT move and the probe call now placed after this frame's rows are rebuilt; `crates/flea-gui/src/list/tests.rs` 431 to 434 for the join's list checks; `crates/flea-gui/src/g2/trash_browser/tests.rs` 501 to 524 for the distinct ink fixture and its role check, with the painted cursor-edge check in its own `edge_tests.rs`; `crates/flea-gui/src/path/paint.rs` 456 to 451 after the entity reads were restored; `crates/flea-gui/src/g2/file_search/contents.rs` 396 to 403 for the localized `Words` its size cell now prints and the lifted-edge helper; and `crates/flea-gui/tests/g1_07/track_frames.rs` 393 to 429 for the installed test theme and the painted-theme check. These two are the files the join newly takes over the 400 hard cap. The join also keeps the ceilings its units raised without a note, each equal to its unit's own file as the unit built it, `crates/flea-gui/src/columns/mod.rs` 404, `crates/flea-gui/src/g2/open_with_properties/card_tests.rs` 474, `crates/flea-gui/src/g2/trash_browser/pane.rs` 456, `crates/flea-gui/src/grid/element/paint.rs` 444, `crates/flea-gui/tests/g1_07/cols_pwid.rs` 420, `crates/flea-gui/tests/g1_08/frames.rs` 441, `crates/flea-gui/tests/g1_08/pictures.rs` 410, `crates/flea-gui/tests/g1_08/view.rs` 420 and `crates/flea-gui/tests/g1_12/view.rs` 475, where the formatter's reflow is the only change since the unit. No code or comment was compressed to meet a cap, and the global limits stay unchanged.

The Qt 6.12 toolchain update re-derives `tests/dialog-board.qml` from 663 to 664 lines with `wc -l`, for the fourteen dialog entries re-recorded under Qt 6.12's one-line text height and the comment that says why.

The G2 compose on the G line join records the ceilings its units reached, each re-derived with `wc -l`: `crates/flea-gui/src/g2/file_ops/model.rs` 594 and `crates/flea-gui/src/g2/file_ops/view.rs` 667 for the confirmation, transfer and job card model and view, `crates/flea-gui/src/g2/file_ops/fix1_tests.rs` 427 for that unit's first review checks, and `crates/flea-gui/src/g2/doc_preview/surface.rs` 407 for the in-process PDF surface. Four rows that two units each raised take the composed file's count: `src/uistate.rs` 853, `src/backend/proto.rs` 408, `src/backend/run.rs` 1252 and `src/uischema.rs` 619. No code or comment was compressed to meet a cap, and the global limits stay unchanged.

The compose fix that passes the window theme to every G2 palette, ink and role read moves two ceilings, each re-derived with `wc -l`: `crates/flea-gui/src/g2/file_ops/draw_tests.rs` 398 to 404, the file it newly takes over the 400 hard cap, and `crates/flea-gui/src/g2/file_ops/fix1_tests.rs` 427 to 433, for the theme read each test window now makes. No code or comment was compressed to meet a cap.

Formatting the composed G2 units with `cargo fmt`, the formatter the CI format check runs, moves thirteen ceilings, each re-derived with `wc -l`: `crates/flea-gui/src/g2/doc_preview/surface.rs` 407 to 440, and twelve files it newly takes over the 400 hard cap, `g2/device_rail/devices.rs` 419, `g2/device_rail/unlock.rs` 421, `g2/device_rail/unlock_tests.rs` 594, `g2/device_rail/view_quad_tests.rs` 517, `g2/model_preview/frame_tests.rs` 512, `g2/model_preview/tests.rs` 410, `g2/settings_pages/board_strings.rs` 886, `g2/settings_pages/draw.rs` 646, `g2/settings_pages/tests.rs` 422, `g2/settings_pages/view.rs` 493, `g2/plugin_settings/page_tests.rs` 596 and `g2/plugin_settings/view.rs` 558, all under `crates/flea-gui/src`. The format changes layout only. No code or comment was compressed to meet a cap.

The gcomp join onto the G line re-derives three scoped ceilings with `wc -l`: `src/backend/run.rs` 1252 to 1254 for the plugins request from the G line beside the search delta event and the trash request field from gcomp; `src/backend/officepdf.rs` 428 and `src/backend/run_session_tests.rs` 582, each the merged file's length. Global limits stay unchanged.

The search worker repair routes the walk landing and a held refresh through the execution gate before a closed stdin can quit. `src/backend/run.rs` moves from its recorded 1254 ceiling (1256 lines at the integration join, already two over it) to 1260, re-derived with `wc -l`, and `src/backend/searchwalk.rs` crosses the 400-line cap at 403 for the test-only probe that marks the walk's final landing send; global limits are unchanged.

The QML menu's unavailable-app rows draw red with no state word, and the review of that change moves `tests/menu-fit.qml` from 448 to 453, re-derived with `wc -l`, because the errored scenes now check that a drawn permissions word still counts toward its row's wanted width and that every unavailable app row fits `Theme.menuWidth`. Global limits are unchanged.

VF-MORE keeps scoped ceilings for the existing menu, rename and navigation owners: `crates/flea-gui/src/g2/context_menus/element.rs` 424, `crates/flea-gui/src/window/rename_field.rs` 414, `crates/flea-gui/src/navigation/mod.rs` 406, `crates/flea-gui/src/navigation/steps.rs` 408, `crates/flea-gui/src/navigation/landing.rs` 425, `crates/flea-gui/src/window/events.rs` 417. These additions carry desktop icons, the shared text-menu route and a selected refresh with a tagged far-row locate. Global limits and unrelated baseline debts are unchanged.

---

Navigation: [architecture index](README.md),
[load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).
Source paths in this reference are relative to the repository root.

VF-FRAMES keeps the global caps unchanged. The menu element's scoped ceiling moves from 415 to 418 lines, re-derived with `wc -l`, for the shared frame-role read and its disabled test-only glyph-paint receipt. The receipt records the ink actually passed to the mounted menu glyph painter.
The retained Quick Look host moves from 400 to 401 lines for the shared palette refresh on first mount and reopening. Its exact scoped ceiling is 401. The gate records parent-identical debt separately.

The English-only test catalogues move one ceiling, re-derived with `wc -l`: `src/tui/model.rs` 1286 to 1292 for the `cfg(test)` English seeding of its catalogue, job status and preview state beside their `cfg(not(test))` defaults, so the host's Omarchy language never changes a test result.
The Trash, side-button and rail reorder fixes move four ceilings, each re-derived with `wc -l`: `crates/flea-gui/src/rail/element.rs` 401 to 424 for the held favourite's faded ink and the reorder bar, `crates/flea-gui/src/g2/rail_places/producer.rs` 402 to 407 for the reorder module and the press that holds a favourite, `crates/flea-gui/src/window/rail_tests.rs` 415 to 418 for the reorder tests' module line, and `crates/flea-gui/src/tabs/host.rs` 412, the file they newly take over the 400 hard cap, for the per-side flag that closes Trash once a tab action lands. No code or comment was compressed to meet a cap, and the global limits stay unchanged.
The TREE-OUTLINE composition keeps the global limits unchanged. The generated key table moves from 397 to 399 lines for the two List outline chords. The List module declaration and the painted check counter move the List module from 411 to 415 lines, and the picker route fixture moves from 401 to 405 for the explicit default outline fields on its two full row literals. The window navigation module moves from 408 to 409 lines for the one call that keeps a lone mark after an in-place open; the handling itself lives in `window/outline.rs`. These are exact `wc -l` composition ceilings. Request row-range classification moves from `run.rs` into `run_rows.rs`; the watch and mount tests move beside their implementation files to keep the changed implementation owners under the hard cap. No test or behavior is removed.

FIX-TWOWIN records seven exact composition ceilings, each re-derived with `wc -l`: `crates/flea-gui/src/g2/file_clipboard/join_tests.rs` 447 for the production-path multi-file clipboard regression; `crates/flea-gui/src/tabs/join_tests.rs` 449 for Enter-below-strip admission and the off-strip refusal; `crates/flea-gui/src/window/rail_tests.rs` 447 for docked-rail keyboard ownership; `crates/flea-gui/src/g2/rail_places/producer.rs` 408 and `crates/flea-gui/src/window/composition.rs` 401 for preserving that ownership on a pointer press; `crates/flea-gui/src/tabs/host.rs` 422 for the acknowledgment trace; and `crates/flea-gui/src/tabs/transfer.rs` 944 for the desktop-drop outcome trace. These bounded additions retain the existing entry points and full assertions. Global limits stay unchanged; the per-file ceilings still reject further growth. No code or comment is compressed.

COMPOSE-M3 records exact scoped ceilings for the small composed overruns below. Each count is re-derived with `wc -l` from the composed cut; the base gate at 5e2da6de passes. These preserve the reviewed unions and their tests without compressing code or comments. Global caps remain unchanged, and each per-file record rejects further growth.

- `src/tui/preview.rs`: 406. Composed preview media/facts and localized fallback state from the TUI family.
- `src/tui/frame_tests.rs`: 408. Preserves both M1 language-aware heading tests and the joined TUI frame assertions.
- `src/backend/contents_review_tests.rs`: 446. Preserves the composed content-search regression fixtures and assertions, and the ignore-glob partial-walk cases.
- `crates/flea-gui/src/columns/geometry.rs`: 428. Combines scaled column geometry with joined divider and target geometry.
- `crates/flea-gui/src/dual/divider_tests.rs`: 446. Retains the divider tests from both the base and composed UI units.
- `crates/flea-gui/src/feedback/spinner_surface_tests.rs`: 402. Retains the composed spinner surface module/test registration.
- `crates/flea-gui/src/g2/drag_drop/rail_drop.rs`: 439. Combines the rail target cues with the existing validated drop owner.
- `crates/flea-gui/src/g2/context_menus/element.rs`: 451. Preserves both localized/scaled menu layout and drawn reader geometry.
- `crates/flea-gui/src/g2/print_convert/tests.rs`: 409. Retains the composed operation-card regressions.
- `crates/flea-gui/src/g2/picker_portal/tests.rs`: 463. Retains the composed picker regression assertions.
- `crates/flea-gui/src/g2/picker_listing/route_ports_tests.rs`: 407. Preserves explicit row and picker preferences fields from the join.
- `crates/flea-gui/src/g2/trash_browser/list.rs`: 419. Retains joined rail navigation and scaled row state.
- `crates/flea-gui/src/g2/trash_browser/trashview_tests.rs`: 413. Retains base and composed Trash rail regression cases.
- `crates/flea-gui/src/g2/listing_filter/tests_flow.rs`: 408. Retains the composed mounted search flow assertions.
- `crates/flea-gui/src/g2/settings_pages/tests.rs`: 457. Retains base and composed scaled Settings assertions.
- `crates/flea-gui/src/navigation/landing.rs`: 429. Combines located selection landing with reviewed navigation behavior.
- `crates/flea-gui/src/navigation/steps.rs`: 409. Retains the composed navigation state plumbing.
- `crates/flea-gui/src/window/dispatch/fileops.rs`: 406. Combines reviewed file operation dispatch with native preview/menu retirement.
- `crates/flea-gui/src/window/dispatch/openwith_tests.rs`: 444. Retains base and composed Open With routing assertions.
- `crates/flea-gui/src/window/dispatch/quick_look_state_tests.rs`: 427. Retains base and composed Quick Look state assertions.
- `crates/flea-gui/src/window/events_ipc.rs`: 425. Combines reviewed plugin actions and richer window IPC observers.
- `crates/flea-gui/src/window/network.rs`: 402. Retains reviewed network placement beside refreshed preview state.
- `crates/flea-gui/src/window/selection_preview_load.rs`: 427. Combines reviewed lazy media, reader, quality and plugin preview delivery.
- `crates/flea-gui/src/window/status.rs`: 408. Retains reviewed status labels and IPC state from the composed units.

COMPOSE-M3 applies the fmt gate to newly unformatted files only. This formatting-only correction expands five TUI files without changing behavior or assertions: `src/tui/parity_candidate_tests.rs` 696, `src/tui/office.rs` 403, `src/tui/preview_locale_tests.rs` 513, `src/tui/cells.rs` 426, `src/tui/parity_listing_tests.rs` 410. Their exact ceilings retain all code and tests. The duplicate navigation steps registry row introduced while composing its new ceiling is removed; its single exact ceiling remains 409. Global limits are unchanged.

The M3 drag-status correction retains a single published held-drag hint by retiring the legacy rail fallback before publishing the shared cue, including repeated lines. The feedback owner stays under the hard cap, so it carries no scoped ceiling; no unrelated ceiling or global limit changes.

The M3 mounted Settings fixture applies its initial font restyle before appending the ordinary wrapping control row. The two-line fixture correction records the exact `crates/flea-gui/src/window/settings/fix1_tests.rs` ceiling at 406, preserving both one-line claim and ordinary wrapping assertions; global limits stay unchanged.
The archive publish fix (issue 370) moves one ceiling, re-derived with `wc -l`: `src/backend/renamecompat.rs` 728 to 738 for `rename_cancellable` and `copy_then_remove_with`, which carry an archive job's cancel into the copy fallback its compress, extract and convert now publish through. `src/backend/archiveops.rs` stands at 270, over the soft budget and under the hard cap, with the copy-fallback publish tests in `src/backend/archiveopsrclone_tests.rs` at 252.

The COMPOSE-M3 closing join removed a duplicate `menu_identity` from `crates/flea-gui/src/g2/context_menus/join.rs`, so its exact ceiling ratchets down to the re-derived `wc -l` count, 437. Global limits are unchanged.

CTL2 RC2 ruling (2026-11-02) records `src/tui/cells.rs` at 428 for the approved Arabic visual-order cells, a scoped increase from 426. The composed `src/i18n/tests.rs` is split into its existing behavior tests and `src/i18n/test_contracts.rs` for catalog-source contracts. Test bodies move byte for byte; no compression or global limit change is used.

copyrelative 2026-10-12 (PR #296, Copy as gains Relative path on `r`), merged onto the 0.4.1 line, moves six ceilings and lowers two, each re-derived with `wc -l` on the merge: `ui/js/Menu.js` 513 to 514 for the seventh leaf, `ui/js/Focus.js` 492 to 493 and `ui/js/Keymap.js` 399 to 400 for its dispatch and generated row, `ui/js/Ops.js` falls 577 to 576 because the listed directory as the base on the paths claim and the refusal in Recent, which stands on "/" so a relative path there would read as relative to the terminal, came in with a shorter comment; `tests/js/keymap.js` 414 to 415, `tests/js/focus.js` 857 to 861 and `tests/js/ops.js` 574 to 597 for the key, the dispatch, the base, the stored claim and the Recent refusal; `ui/PaneMenuActions.qml` falls 527 to 526 because its leaves now copy through `Ops.copyAs` and no longer import `CopyAs`. Global limits and all checks remain intact.

The Highlight today's dates fix (issue 427) moves one ceiling, re-derived with `wc -l`: `crates/flea-gui/src/state.rs` 404 to 407 for the `midnight` wake field, its doc line and its constructor arm. The wake itself lives in `crates/flea-gui/src/window/search_contents.rs`. Global limits are unchanged.

The staged-copy fix moves three ceilings, re-derived with `wc -l`: `src/backend/copyfile.rs` 739 to 797 for the staged file and folder a copy writes, their publish and the removal of a staged folder on failure; `src/backend/renamecompat.rs` 738 to 739 and `src/backend/undo_tests.rs` 439 to 440, one line each that pins a test needing an in-place partial tree. The staging itself lives in `src/backend/copystage.rs` and the leftover sweep in `src/backend/copysweep.rs`, both under the hard cap, and the staging tests are split into `copystage_tests.rs`, `copypublish_tests.rs`, `copyfolder_tests.rs` and `mergestage_tests.rs`. Global limits stay unchanged.

The folder-size cache (issue 390) moves the tests of `src/backend/dirsizeworker.rs` byte for byte, less one level of indentation, into `src/backend/dirsizeworker_tests.rs` (346 lines, under the hard cap). The worker drops from its recorded 577 to 246, so its scoped ceiling is removed. The cache itself lives in `src/backend/dirsizewatch.rs` (298 lines) and its tests in `src/backend/dirsizewatch_tests.rs` (319 lines), both over the soft budget, which only warns, and under the hard cap. `src/backend/mod.rs` reaches 400 for the one module line. Global limits are unchanged.

The 0.4.1 stage join brings the budget back to green with pure moves and recorded ceilings. Every moved item is relocated byte for byte, dedented only where a module body became a file; no code is compressed. Each count below is re-derived with `wc -l`. Global limits are unchanged.

Properties and Permissions in the file menu (F07, menuVersion 1) took `src/uimigrate.rs` from 380 to 553, over the hard cap. Its whole test module moves to `src/uimigrate_tests.rs` (375), still the `tests` child of `src/uimigrate.rs`, which falls to 179. The Locked tile cases, with the shipped hidden list only they use, move from `src/ui_logic_context_menus/places_tests.rs` to `src/ui_logic_context_menus/places_locked_tests.rs` (143); `places_tests.rs` falls from 432 to 292, under the hard cap, so its 402 ceiling row is removed. The same unit and Relative Path in Copy As (F06) took `src/ui_logic_context_menus/build_tests.rs` from 841 to 877: the folder-row Taildrop case and the Open With catalogue case move to `src/ui_logic_context_menus/build_catalogue_tests.rs` (53), which shares the `st` fixture through `pub(super)`, and the ceiling ratchets down to 828. F07 also records `src/uischema.rs` 622 to 628 and `ui/ViewState.qml` 565 to 566 for the menuVersion stamp and the new shipped hidden list, and `crates/flea-gui/src/g2/context_menus/delivery.rs` 403 to 415 for the Open With card a late catalogue answer refreshes.

One Enter on the f and / lines (B01) took `crates/flea-gui/src/window/search.rs` from 395 to 459. `search_line` and `search_landed`, the backend replies the search owner settles, move to `crates/flea-gui/src/window/search_lines.rs` (97), and the ceiling ratchets from 403 to 368. B01 also records `crates/flea-gui/src/window/events.rs` 419 to 421 and `crates/flea-gui/src/window/search_tests.rs` 468 to 481.

Full frame rate HDR playback (B12) took `crates/flea-gui/src/g2/media_preview/helper/mpv.rs` from 350 to 413. Its tone-map filter calls `set_filter`, `drop_filter` and `moving` move to `crates/flea-gui/src/g2/media_preview/helper/mpv_filter.rs` (26), visible to the helper through `pub(super)`, and `mpv.rs` falls to 393.

The SVG watchdog guard (B14A) took `crates/flea-gui/tests/g2_pv1/svg.rs` from 463 to 496. The `Watchdog` guard, its constructor, its `Drop` and its own case move to `crates/flea-gui/tests/g2_pv1/watchdog.rs` (45), which `svg.rs` re-exports for its existing callers, and the ceiling ratchets down to 456.

The copy card spinner (SPIN) records `crates/flea-gui/src/feedback/spinner_surface_tests.rs` 402 to 406. The Save chooser's folder naming (B06) records `crates/flea-gui/src/g2/picker_portal/parity_tests.rs` 416 to 420 and `crates/flea-gui/src/g2/picker_portal/view.rs` 407 to 408.

The j3 join continues the same pass, with the same rules: whole items move, each count is re-derived with `wc -l`, and global limits are unchanged.

The tree mark that opens in place (B11) took `src/backend/tree_outline_tests.rs` from 361 to 411 and `crates/flea-gui/src/window/dispatch/outline_tests.rs` from 393 to 401, both over the hard cap. The one-request outline case moves to `src/backend/tree_outline_request_tests.rs` (51) and the lone-selection case to `crates/flea-gui/src/window/dispatch/outline_selection_tests.rs` (42), each a child module of the file it left, which fall to 365 and 364. B11 also records the generated `ui/js/Keymap.js` 400 to 402, and with the remembered sort direction on a tab switch (B16) `crates/flea-gui/src/window/dispatch/mod.rs` 402 to 406.

B16 took `crates/flea-gui/src/navigation/sort.rs` from 400 to 428. `Size`, `DirSizes` and `wants_sizes`, with the imports only they use, move to `crates/flea-gui/src/navigation/sort_sizes.rs` (131), and the declaration of `sort_json.rs`, whose `impl DirSizes` reads its private fields, moves with them; `sort.rs` re-exports the three, so every `navigation::sort` path still resolves, and falls to 302. `sort_inline_tests.rs` names `RowFacts` itself, since `sort.rs` no longer imports it.

Nearby hosts on Network (N343) took `crates/flea-gui/src/g2/network_shares/mount.rs` from 389 to 407. `peeked` and the `opened` it ends in move to `crates/flea-gui/src/g2/network_shares/mount_peek.rs` (97), beside the other `mount_*` halves of `Mounts`, and `mount.rs` falls to 317. N343 also records `src/uischema.rs` 628 to 630, `crates/flea-gui/src/g2/settings_pages/board_strings.rs` 886 to 888 and `crates/flea-gui/src/window/network.rs` 402 to 408.

The Copy As fold cue (B14V) took `crates/flea-gui/src/g2/context_menus/tests.rs` from 678 to 723. Its two half-row scroll cue cases move to `crates/flea-gui/src/g2/context_menus/scroll_cue_tests.rs` (89), a child module like `text_size_tests.rs`, and the ceiling ratchets down to 638.

The retained QML menu takes the 0.4.1 file menu rule from `src/ui_logic_context_menus` (CIFIX-B): the background keeps Show Hidden Files, Hide Code Icons and Open in Terminal, and the Locked tile names the two rows Settings > Menus still hides. `ui/js/Menu.js` stays at 514. The notice signal and its emit record `ui/ContextMenu.qml` 740 to 743 and its handler `ui/Pane.qml` 1235 to 1236. The 180 first-frame units sum to 1,782,973 bytes, re-derived with the `wc -c` sum used by `tests/startup-objects.sh`, from 1,782,672 bytes on the stage: `ui/js/Menu.js` adds 140, `ui/MenuHost.qml` 80, `ui/Pane.qml` 64 and `ui/js/Settings.js` 17. The stage had already outgrown the 1,780,364 pin by 2,308 bytes (Copy As, the keymap and the menu rows), so the pin moves to 1,782,973. The saved-OFF units in `tests/startup-units-off.txt`, the same list without the three language-mark units, move the same way: 1,669,523 pinned, 1,671,831 on the stage, 1,672,132 with the same 301 bytes.

FX-TRASH takes `src/backend/trashdelete.rs` from 1011 to 1012 (`wc -l`): the Trash view's restore recreates a missing original folder, and its test gains the refusal leg where that folder cannot be made (a file stands in its place), so the item and its record stay in the Trash.

FX-TRASH takes `src/backend/trashbrowse.rs` from 1055 to 1109 (`wc -l`): the Trash view's listing reads gio's escaped `trash::orig-path` line per item, decodes its `\xNN` escapes, and leaves out and logs one item gio cannot describe instead of refusing the whole list; the decoding has its own test and the per-item cases sit in `refusal_tests.rs`.

Renaming the unit-code modules to feature names (B14R: `crates/flea-gui/src/g2/<code>` and `src/ui_logic_<code>`, for example `op1` to `file_ops`) lengthens the path segment in every reference, and `cargo fmt` rewraps the lines that pass the width limit. That moves nine ceilings, each re-derived with `wc -l`: `crates/flea-gui/src/g2/context_menus/delivery.rs` 415 to 417, `crates/flea-gui/src/g2/print_convert/tests.rs` 409 to 410, `crates/flea-gui/src/g2/settings_pages/tests.rs` 457 to 459, `crates/flea-gui/src/g2/trash_browser/trashview_tests.rs` 413 to 415, `crates/flea-gui/src/state.rs` 407 to 408, `crates/flea-gui/src/window/network.rs` 408 to 411, `crates/flea-gui/src/window/rail_tests.rs` 447 to 451, `crates/flea-gui/src/window/settings/fix1_tests.rs` 406 to 409 and `crates/flea-gui/tests/g2_pv1/svg.rs` 456 to 457. It takes eight files over the 400 hard cap, recorded at their new counts: `src/backend/pluginpreview.rs` 402, `crates/flea-gui/src/g2/file_search/i50_query_host_tests.rs` 403, `crates/flea-gui/src/g2/trash_browser/join.rs` 401, `crates/flea-gui/src/palette.rs` 401, `crates/flea-gui/src/window/dispatch/opener/targets.rs` 401, `crates/flea-gui/src/window/dispatch/quick_look_body_tests.rs` 401, `crates/flea-gui/src/window/dispatch/quick_look_reply_tests.rs` 402 and `crates/flea-gui/src/window/selection_preview_render.rs` 402. The format changes layout only, and the rename is a pure move, so no file was split inside it. No code or comment was compressed to meet a cap.

The same rename moves the first-frame pins: `ui/js/Menu.js` names `src/ui_logic_context_menus/build.rs` where it named `src/ui_logic_mn1/build.rs` in the comment over `BACKGROUND_KEEPS`, 10 bytes longer. The 180 first-frame units sum to 1,782,983 bytes and the saved-OFF units to 1,672,142, each re-derived with the `wc -c` sum used by `tests/startup-objects.sh`, so `tests/startup-units.txt` moves from 1,782,973 and `tests/startup-units-off.txt` from 1,672,132. No unit is added and no code changed.

FX-PREVIEW raises the ceiling of `crates/flea-gui/src/window/selection_preview_load.rs` from 427 to 431, the file going from 423 to 431 lines (`wc -l`): the column preview of a file with no known type asks for its first bytes off the UI thread when the preview may load, and the frame compares the row's kind as well as its subject, so a head that reads as text or as a `#!` script mounts the text or code view once the read answers. The comparison and the ask stay beside the frame they guard; no code or comment was compressed to meet a cap.

Exact names (FX-NAMES, 0.4.2) move eleven ceilings, re-derived with `wc -l`, ten by one line and `src/backend/codereq.rs` by two: the line is the `use flea::bytename::ExactText as _;` import that lets each file write a path to the wire as its exact text instead of its lossy spelling, see [exact-names.md](exact-names.md). codereq's second line is `is_json` reading the display spelling, where the extension is. No code moved and nothing was compressed; the new raw-name tests of files at their ceiling sit in child test files. `src/tui/model.rs` 1292 to 1293, `src/tui/office.rs` 403 to 404, `src/tui/preview.rs` 406 to 407, `src/backend/trash.rs` 406 to 407, `src/backend/metareq.rs` 541 to 542, `src/backend/copyfile.rs` 797 to 798, `src/backend/menu_registry.rs` 621 to 622, `src/backend/gvfslist.rs` 513 to 514, `src/backend/renamecompat.rs` 739 to 740, `src/backend/durable.rs` 809 to 810 and `src/backend/codereq.rs` 425 to 427.

Joining exact names (FX-NAMES) into the 0.4.2 line put both sides' changes in one file each, and seven files passed their limits. Each is split by moving code, and no code is compressed. The inline test modules of `src/backend/trashdelete.rs` and `src/backend/trashbrowse.rs` move to `trashdelete/tests.rs` (312) and `trashbrowse/tests.rs` (302), so their ceilings ratchet down to 701 and 808. The request work folder of `src/backend/pluginpreview.rs` moves to `pluginpreview_work.rs` (35), so the file drops to 375 and leaves the table. The collisions question of `src/backend/collide.rs` (`Shown`, `ask`, `collisions_line`) moves to `collide_ask.rs` (63), and the paste question of `src/tui/prompts.rs` moves to `src/tui/prompts/paste_question.rs` (115). The exact-name tests of `src/tui/contents_state_tests.rs` and `src/tui/parity17_flow_tests.rs` move to `contents_exact_tests.rs` and `parity17_exact_tests.rs`; the moved Copy As test also gains the quoted and relative forms, which the join now writes from exact text.

The three Settings > View rows of the 0401-settings-view-c board (Show tabs as icons, Show Omi in empty folders, Rotate empty folder messages) move four recorded ceilings, each re-derived with `wc -l`: `src/uischema.rs` 630 to 646 for the three defaults, their rules, the key list and the default assertions; `crates/flea-gui/src/g2/settings_pages/board_strings.rs` 888 to 893 for the three board labels and two marks; `crates/flea-gui/src/tabs/bar.rs` 487 to 495 for the icons flag, its fixed width, the close slot it drops and the frame field; and `crates/flea-gui/src/window/settings/apply.rs` 402 to 403 for the one call that hands the empty folder rows to every hero. The empty folder look lives in `crates/flea-gui/src/g2/status_feedback/hero_look.rs` and the tab marks with their path tip in `crates/flea-gui/src/tabs/icons.rs`, both under the soft budget. No code or comment was compressed to meet a cap, and the global limits stay unchanged.

FX-I18N takes `crates/flea-gui/src/g2/settings_pages/draw.rs` from 646 to 648 (`wc -l`, 650 on its own branch, 648 once joined with FX-LOOKS): a pane line carries the wrapping hint's units as the pane measured and placed them, one documented field and its empty value in the two constructors, so the drawn hint breaks only between units and never inside a key chord. The unit packing and the right-to-left spacing live in `geometry.rs` and `hint_bidi.rs`. Global limits are unchanged.

FX-SLOWDISK takes `src/backend/durable.rs` from 809 to 823 (`wc -l`): a FAT batch that counts each small file when it is written now also confirms once the files that skipped their own confirm hold one 8 MiB confirm slice (`HELD_BYTES`, the `held_bytes` field, the unconfirmed count `hold` takes and its reset in `release_held`), so files just under the 1 MiB first slice never run 64 files ahead of the drive, and `dest_is_durable` asks `entry_is_durable_under`, which adds the wider removable-disk read in `src/backend/removable.rs` (94), a child of `extclass.rs` because `src/backend/mod.rs` sits at its recorded ceiling. The byte-bound tests go to their own child module, `src/backend/durable_bytes_tests.rs` (162), declared beside `durable_tests.rs`, which stays at its 1396 ceiling.

The deep-tree copy fixes (FX-COPY) move the tree copy out of `src/backend/copyfile.rs` (797 to 783, its ceiling ratcheting down to match) into `src/backend/copytree.rs` (308), beside the bounded-descriptor walk and removal in `src/backend/deeptree.rs` (275), and the permanent-delete parent lookup into `src/backend/trashdelete/parents.rs` (112), so `src/backend/trashdelete.rs` falls from 1,007 to 996 and its ceiling from 1,011 to 996. The check that a written file closed cleanly and that its destination shows all of it before a move lets the source go takes `src/backend/landed.rs` (162). Their tests take child modules: `src/backend/copydeep_tests.rs` (362) with its long-name child `src/backend/copyname_tests.rs` (53), `src/backend/copymove_tests.rs` (185), `src/backend/copywire_tests.rs` (308), `src/backend/landed_tests.rs` (209) and `src/backend/trashdelete/parents_tests.rs` (196). Four ceilings rise, re-derived with `wc -l`: `src/backend/movebatch.rs` 477 to 478 for the arm that journals a landed copy the move could not take back, `src/backend/durable.rs` 809 to 837 for opening a folder whose path passes PATH_MAX and for checking the close of each file a FAT batch holds until its syncfs, `src/backend/renamecompat.rs` 739 to 778 for the landing check before a cross-device rename removes its source, with its tests, and `src/backend/movebatch_tests.rs` 752 to 783 for a batch copy the destination shows short. Global limits do not change.

Joining the deep-tree copy fixes (FX-COPY) after exact names keeps both: `copy_name` in `src/backend/ops.rs` makes its NAME_MAX cut on the name's own bytes, never inside a character, so a long name that is not UTF-8 is shortened instead of refused, and `src/backend/copyname_tests.rs` gains that case and a run of stray continuation bytes (77), while `src/backend/copywire_tests.rs` gains a raw-named deep folder and a long raw name copied over the wire by their own bytes (308 to 367). `src/backend/trashdelete.rs`, whose tests had already moved to `trashdelete/tests.rs`, takes FX-COPY's parent lookup move and its ceiling ratchets to 690. The exact-names paragraph above names one more line in `src/backend/copyfile.rs`, `src/backend/menu_registry.rs`, `src/backend/renamecompat.rs` and `src/backend/durable.rs`, but those four files carry no exact-names change, so their ceilings are re-derived with `wc -l` on the joined tree: 783, 621, 778 and 837. `src/backend/run.rs` takes the line's watch, AirDrop and exact-names lines beside FX-COPY's file-size signal handler, and its ceiling moves from 1274 to 1278, the merged file's length. `src/backend/renamecompat.rs` then moves from 778 to 822: FX-COPY's move preflight and take-back refused an archive job's stage that its drive will not let go, which the line publishes whole (issue 370), so the copy fallback now knows whether it moves a person's item or a job's own stage, and only an item keeps the preflight and the take-back, which its rename refusal test now reaches through `rename_path`; the lines this join wrote there and in `copy_name` take rustfmt's layout.

Joining FX-COPY after FX-SLOWDISK carries both units' additions in `src/backend/durable.rs` (FX-COPY's long-path open and held-file close checks, FX-SLOWDISK's held-byte count), so the joined file goes from 823 to 851 (`wc -l`). Nothing was compressed or moved.

FX-MISC records the generated `ui/js/Keymap.js` 402 to 403 (`wc -l`) for the one row that binds Ctrl+P to Print in the window's key table, which the menu's Print… hint now reads. The Settings view choice and its ui.json memory, which now remember Dual, move from `crates/flea-gui/src/window/settings/apply.rs` to `crates/flea-gui/src/window/settings/view_choice.rs` (47), so `apply.rs`, joined with the Settings > View rows above, falls from 403 to 368 and its row is removed.

FX-F3 raises the generated `ui/js/Keymap.js` ceiling from 403 to 410 lines, measured with `wc -l`. One row binds F3 to Dual pane in the GUI listing for every preset. Six generated lines keep a short function key visible when a long preset chord leaves no room for both, so the Windows sheet shows F3. The file comes from `keys.toml` through `tools/flea-keymap-gen`; generated rows and their presentation stay together, and the global file limits remain unchanged.

FX-POLISH changes four ceilings, each re-derived with `wc -l`; the fourth, `tests/js/keymap.js`, is in the next paragraph. `src/backend/run.rs` goes from 1278 to 1280: one call under a one-line comment clears, at backend start, the archive stages a killed Flea left in the cache's work folder. The call sits after the worker entries and before the first listing, and the sweep runs on its own thread; the sweep itself is `src/backend/workhome.rs`. The search line's Ctrl+Return metadata and frontend filtering take generated `ui/js/Keymap.js` from 402 to 404. The Trash row ground and cursor edge move from `crates/flea-gui/src/g2/trash_browser/list.rs` to `list_ground.rs` (28), beside the new grey cursor branch, and the list's ceiling ratchets down from 419 to 402. No code or comment was compressed to meet a cap, and the global limits stay unchanged.

The search strip's existing Ctrl+Return is recorded as a sheet-only row so it does not bind other editors or change the TUI. Its four regression lines in `tests/js/keymap.js` check the GUI row, its absence from the TUI sheet, and unchanged editor dispatch for each preset, taking the recorded ceiling from 415 to 419. The generated JavaScript stays at 404 lines: two dispatch rows are replaced by sheet-only metadata and frontend filtering. The generator and its Rust presentation share that metadata; the keymap linter's binding rules are unchanged.

Joining FX-POLISH after FX-F3 carries both units' generated rows in `ui/js/Keymap.js` (FX-F3's F3 row and short function key lines, FX-POLISH's sheet-only Ctrl+Return row), so the joined file goes from 410 to 412 lines (`wc -l`) and its ceiling follows. The file comes from `keys.toml` through `tools/flea-keymap-gen`; nothing was compressed.

Settings > View > Highlight on hover (0401-settings-hover, F03) moves two recorded ceilings, each re-derived with `wc -l`: `src/uischema.rs` 646 to 650 for the default, its rule, the key list and the default assertion; `crates/flea-gui/src/g2/settings_pages/board_strings.rs` 893 to 894 for the board label. The window-wide value lives in `crates/flea-gui/src/list/hover_wash.rs`, under the soft budget. No code or comment was compressed to meet a cap, and the global limits stay unchanged.

The same setting moves `crates/flea-gui/src/g2/trash_browser/list.rs` from its recorded 402 lines (after FX-POLISH moved the row grounds into `list_ground.rs`) to 405: a stored paint flag, its default and a prepaint refresh. The pointer index remains available when hover highlighting is off, and a setting change takes effect on the next frame even without pointer movement. This follows the list's separate pointer fact and paint flag without changing its selection or cursor grounds.

## Mount Trash contribution

The mount Trash integration adds one module declaration and the topdir fallback to the existing batch and restore path. Its ceilings are `src/backend/mod.rs` at 408 and `src/backend/trash.rs` at 420 lines, each measured with `wc -l`. The new mount parser and existing mount enumeration move unchanged into `mountinfo/topdir.rs` so mountinfo stays below the hard cap. Consolidating the direct rename loops retains the home-first ordering and handles an EXDEV fallback on a bind mount without duplicating the result handling. Storage validation, records, and tests live in separate files under `src/backend/topdirtrash/`; the existing Trash browser delegates mount-specific rows to `trashbrowse/topdir.rs`. These ceilings do not authorize unrelated growth.

Joining the mount Trash contribution with FX-SEARCHKEEP records `src/backend/mod.rs` at 409 (`wc -l`). Each side took the 407-line file to 408 with one module declaration, `pub(crate) mod topdirtrash;` here and `mod searchremap;` there, and the joined file carries both. Global limits remain unchanged; no code or comments were compressed.

## Search scope initialization

Opening search in the current folder adds one scope assignment and its comment at the existing fresh-open boundary in `crates/flea-gui/src/window/search.rs`. Registering the separate regression module brings the file to 369 lines, measured with `wc -l`, so its recorded composition ceiling moves from 368 to 369, below the 400-line Rust hard cap. The navigation, scope-history and dual-pane regression bodies remain in separate test files. This ceiling covers only this initialization and test wiring.

## Clippy argument grouping

The clippy `too_many_arguments` and `type_complexity` grouping (RUST-PERFECT A2) adds each named type beside the function it serves, so four files already over the cap move their recorded ceilings, each re-derived with `wc -l`: `src/backend/run.rs` 1286 to 1289 for `RequestContext`, `src/backend/menu_registry.rs` 621 to 624 for the `IconCache` alias, `src/tui/preview.rs` 407 to 410 for the `RunningRead` alias, and `src/backend/movebatch_tests.rs` 783 to 789 for the `Staging` helper type. `src/backend/ordering.rs` would have crossed 400 with `SortKey`, so the struct has its own module, `src/backend/sortkey.rs`, and `src/backend/mod.rs` moves from 409 to 410 for its declaration.

## Preview scroll first-screen reads

The preview scroll host reads a code or CSV view's first-screen coverage through its `coversScreen()` function, at the moment a scroll is handled, instead of through the `firstScreen` binding, so a contentY write never runs inside that binding's change notice. The two stubs in `tests/preview-scroll.qml` that stand in for code views answer the function as well. The test adds a code stub whose `firstScreen` lags its `coversScreen()` answer, a swap stub that counts holds, and three steps that pin both branches: `moved()` follows the fresh answer, and the `firstScreen` notice writes no contentY and defers the move a turn. The test's recorded ceiling moves from 523 to 580, re-derived with `wc -l`. `ui/CsvTable.qml` stays under the 400-line cap at 399. No code or comment was compressed to meet a cap.

## Trash announce before the folder syncs

A Trash batch whose items all rename into a Trash in-process announces its `trashed` line before the folder syncs, the way a gio batch already announces before its settle list (LAT-REMEASURE, 0.4.4). The early announce is one guarded call with its comment in `trash_announcing`, next to the rename loop whose results it reports, so `src/backend/trash.rs` moves from 420 to 425 lines, measured with `wc -l`. Its pin sits in `src/backend/trashfast_tests.rs` at 297, below the cap. This ceiling does not authorize unrelated growth.

## A many-file copy's undo list

A copy of many selected files hands its finished steps to `src/backend/undolist.rs` as it runs, so `src/backend/opsreq.rs` moves from 605 to 617 lines, measured with `wc -l`: the entry point that takes the history's folder, the argument it passes on, and the two calls that gather and finish the list. The list itself is three files under the cap: `undolist.rs`, `undolistrecord.rs` and `undolistrun.rs`. This ceiling does not authorize unrelated growth.

## The fullscreen key

F11 is one new row in `keys.toml` for every preset (#1094), so the generated `ui/js/Keymap.js` moves from 444 to 445 lines, measured with `wc -l`. The file comes from `keys.toml` through `tools/flea-keymap-gen`; nothing was compressed. This ceiling does not authorize unrelated growth.
