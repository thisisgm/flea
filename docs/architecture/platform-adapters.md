# Platform adapters

Part of the [architecture index](README.md). See also the
[seven load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).

## Zero-cost compile-time OS delegates

Every desktop OS has its own fastest kernel primitives for enumeration, file cloning, watching,
trash, heap trim, and shell integration, while everything above them (wire protocol, listing arena,
sorting, search ranking, parallel tree walk, transfer failure tracking, undo, thumbnails queue) is
OS-neutral Rust.

```text
src/native/                    OS-neutral core: wire, listings, sort, search, sizes, transfers, undo, CLI
src/native/platform.rs         Per-concern static delegate traits (OsMeta, PathFs, DirEnum, DirWatch,
                               FileOps, TrashBin, DesktopShell, Clipboard, Thumbs, HostProc)
src/platform/linux/native/     Linux delegate: dirfd/fstatat, FICLONE + copy_file_range, inotify + eventfd, statfs
src/platform/windows/native/   Win32 delegate: FileFullDirectoryInfo, CopyFileExW, FileDispositionInfoEx, ReadDirectoryChangesW, Recycle Bin
src/platform/macos/native/     macOS delegate: getattrlistbulk, APFS clonefile, kqueue EVFILT_VNODE, statfs, ~/.Trash, pbcopy/pbpaste
src/platform/portable/         POSIX fallback & shared dirfd/XDG helpers for other Unix targets
src/heap/{linux,windows,macos}.rs  OS page return (malloc_trim, HeapCompact+EmptyWorkingSet, malloc_zone_pressure_relief)
```

**Zero runtime overhead, zero dead code, zero extra idle resources.**
- `platform::Os` names one zero-sized type (`Linux`, `Windows`, `MacOs`, or `Portable`) chosen at
  compile time. There are no `dyn` trait objects, no vtables, and no runtime OS branches: LLVM
  monomorphizes and inlines every delegate call directly into the caller.
- Only the target OS's delegate module is compiled into that OS's binary.
- All three native directory watchers block in the kernel with zero periodic timer wakeups
  (`inotify` + `eventfd` on Linux, overlapped `ReadDirectoryChangesW` on Windows, `kqueue`
  `EVFILT_VNODE` on macOS).
- Idle lane and thumbnail workers retire after 30 s of inactivity (releasing thread stacks, Win32
  COM apartments, and GDI handles with zero periodic wakeups).

**Why Linux's `src/backend/` stays untouched beside the delegate layer.**
Linux production runs `src/backend/` for deep Linux-only hardening (`openat`/`renameat2` `DirFd`
TOCTOU protection, `btrfs` subvolume aliases, `bwrap` sandboxing, `gvfsd-fuse`/MTP/udisks2).
Keeping `src/platform/linux/native/` aligned with the same per-concern traits lets Linux run and
benchmark the full shared `flea-native-tests` suite against real kernel syscalls (`inotify`,
`FICLONE`/`copy_file_range`, `fstatat`) while pure-Rust hot paths can be shared incrementally.

### What the core promises

- **Nothing slow runs on the request loop.** `lanes.rs` starts named threads on demand and retires
  idle ones after 30 s. Changes to files share one lane in order; transfers, archives, previews,
  peeks, sizes and queries each have their own.
- **Rows become paths when a request arrives.** A queued change never acts on whatever a later
  listing put at the same row.
- **A source goes only once its copy is whole.** `tree::Plan::run` tracks per-item completion and
  never deletes a source whose copy had a failure or cancel, reporting it in `retryPaths`.
- **A listing is two allocations.** Names sit in one arena beside fixed-size rows; sorting uses
  16-byte pure-integer keys with recursive 8-byte tie-run re-keying (immune to single-outlier
  prefix collapse).
- **Walks go parallel only when wide.** `walk.rs` runs on the calling thread and spawns helpers
  only once four directories wait.

### Adding or optimizing an OS capability

1. Optimize inside the relevant per-concern module under `src/platform/<os>/native/` (for example,
   wiring native macOS QuickLook / `NSPasteboard` into `Thumbs` / `Clipboard`, or tuning kernel
   copy/delete flags per filesystem).
2. Run `cargo test -p flea-native-tests` on the target OS to verify the full shared contract.

`flea` builds natively for Linux, Windows (`x86_64-pc-windows-msvc`), and macOS
(`aarch64-apple-darwin`) today. `crates/flea-gui` builds for Linux and Windows (D3D11 + DirectWrite);
macOS GUI still awaits a macOS GPUI platform integration.

---

Navigation: [architecture index](README.md),
[load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).
