# Platform adapters

Part of the [architecture index](README.md). See also the
[seven load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).

## Platform adapters

Linux runs `src/backend`. Every other desktop runs `src/native`, one backend written once, over a thin
adapter for its system. `src/main.rs` makes that choice and nothing else does.

```text
src/native/             wire protocol, listings, sort, search, sizes, transfers, undo, previews, CLI
src/native/platform.rs  the `Platform` trait: everything a system has to supply
src/platform/windows/native/   Win32
src/platform/portable/         std and POSIX: the tests run on it, and macOS starts from it
```

**The adapter is chosen at compile time.** `platform::Os` names one type, so a call into it is a direct
call and a missing method is a compile error. There is no trait object and no runtime check.

**A method belongs in the trait only if systems differ on it.** `copy_file` does; copying a tree does not,
so `tree.rs` owns the walk, the pool, the failures and the cancelling, and a new system gets all of it
from one file copy. Keep it that way: when an adapter grows a loop over files, the loop is in the wrong
place.

### What the core promises

- **Nothing slow runs on the request loop.** `lanes.rs` holds named threads that start on first use.
  Changes to files share one lane, so they happen in the order they were asked for; transfers,
  archives, previews, peeks, sizes and queries each have their own. A listing gets 400 ms to answer in
  order; past that it carries on alone, so a dead network share cannot freeze the window.
- **Rows become paths when a request arrives.** A queued change can never act on whatever a later listing
  put at the same row.
- **A source goes only once its copy is whole.** `tree::Plan::run` answers per item. A move across volumes
  deletes nothing that had a failure or a cancel, and reports it in `retryPaths`.
- **A listing is two allocations.** Names sit in one arena beside fixed-size rows, and sorting compares an
  eight-byte key before it reads a name.
- **Walks are parallel only when a tree is wide.** `walk.rs` starts on the calling thread and brings in
  helpers once four folders wait.

### Adding a system

1. Copy `src/platform/portable/mod.rs` to `src/platform/<system>/native/mod.rs` and point `platform_os`
   at it in `src/lib.rs` and `crates/flea-native-tests/src/lib.rs`.
2. Replace methods one at a time. The portable ones work but are not fast: `read_dir` stats every file
   and `watch` polls. On macOS the likely replacements are `getattrlistbulk` for `read_dir`,
   `clonefile`/`copyfile` for `copy_file`, FSEvents for `watch`, `NSFileManager` for `trash`,
   `NSPasteboard` for the clipboard and QuickLook for `thumbnail`.
3. `cargo test -p flea-native-tests` runs the shared suite on that system. The library's own tests need
   Linux.

`flea` builds for macOS today on the portable adapter. The window does not: `crates/flea-gui` and the
GPUI fork still need a macOS platform.

---

Navigation: [architecture index](README.md),
[load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).
