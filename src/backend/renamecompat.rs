// Linux's atomic no-clobber rename, plus the measured mounts that need a safe caller-owned copy fallback.
use crate::backend::mountinfo::mount_type_in;
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::ffi::{c_char, CString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[path = "renamecompat_copy.rs"]
mod copy;
#[cfg(test)]
pub(crate) use copy::copy_then_remove;
use copy::copy_then_remove_with;
#[path = "renamebatch.rs"]
pub(crate) mod batch;
#[path = "renamecompat_link.rs"]
mod link;
use link::{link_step, noreplace_fallback, rename_unflagged, BatchLinks, LinkSupport, Linked};

// Both paths passed here are absolute, so renameat2 never consults AT_FDCWD.
const AT_FDCWD: i32 = -100;
const RENAME_NOREPLACE: u32 = 1;
pub(crate) const EINVAL: i32 = 22;
// GVFS answers a WebDAV rename with EIO instead of refusing it outright.
const EIO: i32 = 5;
// The error a copy-fallback rename answers when its folder would not confirm and the copy went back.
pub const RENAME_UNCONFIRMED: &str = "the drive did not confirm the folder, so the rename was undone";
const EXDEV: i32 = 18;
pub(crate) const EPERM: i32 = 1;
pub(crate) const ENOSYS: i32 = 38;
const EMLINK: i32 = 31;
pub(crate) const EOPNOTSUPP: i32 = 95;
const EEXIST: i32 = 17;
// The kinds a half-succeeded rename answers; ui/js/Errors.js words each and ui/PaneWire.qml refreshes on both.
pub(crate) const KEPT: &str = "rename-kept";
pub(crate) const STRANDED: &str = "rename-stranded";

// A person's item must stay whole when it will not go; a job's own stage leaves its landed copy as the result instead.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Item,
    Stage,
}

unsafe extern "C" {
    fn renameat2(
        olddirfd: i32,
        oldpath: *const c_char,
        newdirfd: i32,
        newpath: *const c_char,
        flags: u32,
    ) -> i32;
}

pub(crate) enum RenameFail {
    CopyEligible(io::Error),
    Hard(io::Error),
    Linked(io::Error),
}

// Callers that only rename receive the original error.
pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    try_rename_noreplace(from, to).map_err(|fail| match fail {
        RenameFail::CopyEligible(error) | RenameFail::Hard(error) | RenameFail::Linked(error) => error,
    })
}

// The atomic step alone: a mount without the flag answers its errno here, and nothing weaker is tried in its place.
pub(crate) fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    let c_from = path_c(from)?;
    let c_to = path_c(to)?;
    #[cfg(test)]
    batch::fake::flag(to)?;
    if let Some(code) = take_forced_rename_error() {
        return Err(io::Error::from_raw_os_error(code));
    }
    #[cfg(test)]
    super::renametiming::mark("syscall_begin");
    // SAFETY: both CStrings outlive the call, so each pointer is valid and NUL-terminated, and the kernel keeps neither.
    let rc = unsafe {
        renameat2(
            AT_FDCWD,
            c_from.as_ptr(),
            AT_FDCWD,
            c_to.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    let done = if rc == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    #[cfg(test)]
    super::renametiming::mark("syscall_end");
    done
}

pub(crate) fn try_rename_noreplace(from: &Path, to: &Path) -> Result<(), RenameFail> {
    let Err(error) = rename_exclusive(from, to) else {
        return Ok(());
    };
    match error.raw_os_error() {
        Some(EINVAL | EOPNOTSUPP) if is_self_descendant(from, to) => {
            Err(RenameFail::Hard(io::Error::from_raw_os_error(EINVAL)))
        }
        Some(EINVAL) if force_copy_fallback() => Err(RenameFail::CopyEligible(error)),
        Some(EINVAL | EOPNOTSUPP) => noreplace_fallback(from, to, true),
        Some(EXDEV) => Err(RenameFail::CopyEligible(error)),
        _ if needs_gvfs_webdav_fallback(from, &error) => Err(RenameFail::CopyEligible(error)),
        _ => Err(RenameFail::Hard(error)),
    }
}

// A directory moving strictly below itself fails hard instead of recursing through the copy fallback.
fn is_self_descendant(from: &Path, to: &Path) -> bool {
    if to == from || !from.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return false;
    }
    if let (Some(base), Some(parent)) =
        (canonical_lenient(from), to.parent().and_then(canonical_lenient))
    {
        return parent == base || parent.starts_with(&base);
    }
    !to.components().any(|p| matches!(p, Component::ParentDir)) && to.starts_with(from)
}

// Canonicalize the deepest existing ancestor and reattach what does not exist yet.
fn canonical_lenient(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().or_else(|| Some(canonical_lenient(path.parent()?)?.join(path.file_name()?)))
}

fn plain_rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    if let Some(code) = FAIL_PLAIN_RENAME.with(|fail| fail.replace(None)) {
        return Err(io::Error::from_raw_os_error(code));
    }
    #[cfg(test)]
    let _alone = batch::fake::plain(to);
    std::fs::rename(from, to)
}

#[cfg(test)]
thread_local! {
    static FAIL_RENAMEAT2: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static FAIL_HARD_LINK: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static FAIL_LINK_PROBE: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static TEST_MOUNT_TYPE: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
    static FAIL_TARGET_STAT: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static FAIL_PLAIN_RENAME: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static FAIL_TWIN_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_TWIN_FORWARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_TAKE_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FORCE_COPY_FALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BEFORE_FALLBACK_LINK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub fn test_force_copy_fallback(force: bool) { FORCE_COPY_FALLBACK.with(|flag| flag.set(force)); }
#[cfg(test)]
fn force_copy_fallback() -> bool { FORCE_COPY_FALLBACK.with(|flag| flag.get()) }
#[cfg(not(test))]
fn force_copy_fallback() -> bool { false }
#[cfg(test)]
pub(crate) fn test_rename_mount(fstype: Option<&'static str>) { TEST_MOUNT_TYPE.with(|m| m.set(fstype)); }
#[cfg(test)]
pub(crate) fn test_fail_plain_rename(code: i32) { FAIL_PLAIN_RENAME.with(|f| f.set(Some(code))); }
#[cfg(test)]
pub fn test_force_fallback(force: bool) { FAIL_RENAMEAT2.with(|f| f.set(force.then_some(EINVAL))); }
#[cfg(test)]
pub(crate) fn test_fail_renameat2(code: i32) { FAIL_RENAMEAT2.with(|f| f.set(Some(code))); }

#[cfg(test)]
pub(crate) fn test_fail_take_back() {
    FAIL_TAKE_BACK.with(|fail| fail.set(true));
}
#[cfg(test)]
pub(crate) fn test_fail_target_stat(code: i32) { FAIL_TARGET_STAT.with(|f| f.set(Some(code))); }
#[cfg(test)]
pub(crate) fn test_fail_hard_link(errno: Option<i32>) { FAIL_HARD_LINK.with(|f| f.set(errno)); }
#[cfg(test)]
pub(crate) fn test_fail_hard_link_probe(errno: Option<i32>) { FAIL_LINK_PROBE.with(|f| f.set(errno)); }
#[cfg(test)]
pub(crate) fn test_before_fallback_link(hook: Option<Box<dyn FnOnce()>>) {
    BEFORE_FALLBACK_LINK.with(|slot| *slot.borrow_mut() = hook);
}
#[cfg(test)]
pub(crate) fn test_fallback_hooks_armed() -> bool {
    FAIL_RENAMEAT2.with(|f| f.get().is_some())
        || FAIL_HARD_LINK.with(|f| f.get().is_some())
        || BEFORE_FALLBACK_LINK.with(|s| s.borrow().is_some())
}

// A test hook answers first when armed, so a linkless filesystem is reachable without one.
pub(crate) fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    if let Some(code) = FAIL_HARD_LINK.with(|fail| fail.replace(None)) {
        return Err(io::Error::from_raw_os_error(code));
    }
    #[cfg(test)]
    batch::fake::link(from, to)?;
    std::fs::hard_link(from, to)
}

fn probe_hard_link(from: &Path, probe: &Path) -> io::Result<()> {
    #[cfg(test)]
    if let Some(code) = FAIL_LINK_PROBE.with(|fail| fail.replace(None)) {
        return Err(io::Error::from_raw_os_error(code));
    }
    #[cfg(test)]
    batch::fake::link(from, probe)?;
    std::fs::hard_link(from, probe)
}

fn take_forced_rename_error() -> Option<i32> {
    #[cfg(test)]
    {
        FAIL_RENAMEAT2.with(|fail| fail.replace(None))
    }
    #[cfg(not(test))]
    {
        None
    }
}

// Rename uses the atomic syscall everywhere except a measured fallback, which copies exclusively before removing the source.
pub(crate) fn rename_path(from: &Path, to: &Path) -> Result<(), FleaError> {
    rename_path_with_retry(from, to, &mut true)
}

// Carry cleanup failures to Undo without changing the error kind sent to callers.
pub(crate) fn rename_path_with_retry(from: &Path, to: &Path, retry_safe: &mut bool) -> Result<(), FleaError> {
    if is_same_item_for_move(from, to) {
        return case_twin_move_with_retry(from, to, retry_safe);
    }
    rename_inner(from, to, retry_safe)
}

// One rename without the case-twin check, so the twin's own temp steps never recurse.
fn rename_inner(from: &Path, to: &Path, retry_safe: &mut bool) -> Result<(), FleaError> {
    rename_source(from, to, &AtomicBool::new(false), Source::Item, retry_safe)
}

// A job's staged result lands here, so its copy fallback stops on the job's own cancel, and a stage that will not go still publishes (issue 370).
pub(crate) fn rename_cancellable(from: &Path, to: &Path, cancel: &AtomicBool) -> Result<(), FleaError> {
    rename_source(from, to, cancel, Source::Stage, &mut true)
}

fn rename_source(
    from: &Path,
    to: &Path,
    cancel: &AtomicBool,
    source: Source,
    retry_safe: &mut bool,
) -> Result<(), FleaError> {
    match try_rename_noreplace(from, to) {
        Ok(()) => Ok(()),
        Err(RenameFail::CopyEligible(_)) => copy_then_remove_with(from, to, cancel, source, retry_safe),
        Err(RenameFail::Hard(error)) => Err(link::refused(to, &error)),
        Err(RenameFail::Linked(error)) => {
            *retry_safe = false;
            Err(link::refused(to, &error))
        }
    }
}

// Two paths naming one inode are one case twin, so a no-clobber rename takes the temp path.
pub(crate) fn is_same_item_for_move(from: &Path, to: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (from.symlink_metadata(), to.symlink_metadata()) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

// How many temp sibling names a case twin tries before giving up rather than looping forever.
const CASE_TRIES: usize = 100;
// One number per twin, so two twins that move at the same time never meet on one temp name.
static CASE_SEQ: AtomicU64 = AtomicU64::new(0);

// A case twin moves via a temp sibling, so undo and redo share the path the rename took.
pub(crate) fn case_twin_move(from: &Path, to: &Path) -> Result<(), FleaError> {
    case_twin_move_with_retry(from, to, &mut true)
}

fn case_twin_move_with_retry(from: &Path, to: &Path, retry_safe: &mut bool) -> Result<(), FleaError> {
    let parent = from.parent().unwrap_or(Path::new("/"));
    let twin = CASE_SEQ.fetch_add(1, Ordering::Relaxed);
    for n in 0..CASE_TRIES {
        let temp = parent.join(format!(".flea-case-{}-{}-{}", std::process::id(), twin, n));
        if temp.symlink_metadata().is_ok() {
            continue;
        }
        if let Err(error) = rename_inner(from, &temp, retry_safe) {
            return Err(if error.where_ == STRANDED { kept_temp(&temp, from, error) } else { error });
        }
        if to.symlink_metadata().is_ok() {
            // A hardlink twin is a real second name, so the temp goes back and the rename is refused.
            if let Err(back) = move_back(&temp, from, retry_safe) {
                *retry_safe = false;
                return Err(kept_temp(&temp, from, back));
            }
            return Err(FleaError { where_: "rename".to_string(), path: from.to_string_lossy().to_string(), msg: "an item with that name is already here".to_string() });
        }
        if let Err(error) = move_forward(&temp, to, retry_safe) {
            if let Err(back) = move_back(&temp, from, retry_safe) {
                *retry_safe = false;
                return Err(kept_temp(&temp, from, back));
            }
            return Err(error);
        }
        return Ok(());
    }
    Err(FleaError { where_: "rename".to_string(), path: from.to_string_lossy().to_string(), msg: "an item with that name is already here".to_string() })
}

// The move-back a twin strands on, injectable in tests so a failed restore needs no sick filesystem.
fn move_back(temp: &Path, from: &Path, retry_safe: &mut bool) -> Result<(), FleaError> {
    #[cfg(test)]
    if FAIL_TWIN_BACK.with(|flag| flag.replace(false)) {
        return Err(from_io("rename", &from.to_string_lossy(), &std::io::Error::from_raw_os_error(EIO)));
    }
    rename_inner(temp, from, retry_safe)
}

// The forward step a twin strands on, injectable in tests like the move-back beside it.
fn move_forward(temp: &Path, to: &Path, retry_safe: &mut bool) -> Result<(), FleaError> {
    #[cfg(test)]
    if FAIL_TWIN_FORWARD.with(|flag| flag.replace(false)) {
        return Err(from_io("rename", &to.to_string_lossy(), &std::io::Error::from_raw_os_error(EIO)));
    }
    rename_inner(temp, to, retry_safe)
}

// A test fails the next twin move-back, so the kept-temp error needs no unwritable parent.
#[cfg(test)]
pub fn test_fail_twin_back() {
    FAIL_TWIN_BACK.with(|flag| flag.set(true));
}

// A test fails the next twin forward step, so the stranded forward arm needs no sick filesystem.
#[cfg(test)]
fn test_fail_twin_forward() {
    FAIL_TWIN_FORWARD.with(|flag| flag.set(true));
}

// A stranded twin answers its own kind with the source path, so the rename request closes and msg names the temp leaf.
fn kept_temp(temp: &Path, from: &Path, back: FleaError) -> FleaError {
    FleaError { where_: STRANDED.to_string(), path: from.to_string_lossy().to_string(), msg: format!("the file was left as {} in this folder: {}", temp.file_name().unwrap_or_default().to_string_lossy(), back.msg) }
}

// WebDAV uses the GVFS root snapshot; other FUSE fallbacks need the source mount type.
pub(crate) fn needs_copy_fallback(from: &Path, error: &io::Error) -> bool {
    if needs_gvfs_webdav_fallback(from, error) {
        return true;
    }
    // The errno answers first, so an ordinary collision never reads and parses the whole mount table.
    fuse_fallback_errno(error) && needs_fuse_fallback_in(from, error, &rename_mountinfo())
}

fn fuse_fallback_errno(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(EINVAL | ENOSYS | EOPNOTSUPP))
}

fn rename_mountinfo() -> String {
    #[cfg(test)]
    if let Some(fstype) = TEST_MOUNT_TYPE.with(|mount| mount.get()) {
        return format!("1 0 0:1 / / rw - {fstype} remote: rw\n");
    }
    flea::mount_table::read().unwrap_or_default()
}

// Sample input: "/run/user/1000/gvfs/dav:host=slot,ssl=true/notes.txt" with EIO.
fn needs_gvfs_webdav_fallback(from: &Path, error: &io::Error) -> bool {
    error.raw_os_error() == Some(EIO)
        && super::gvfsroot::gvfs_split(&super::opsreq::destdir::spelled(from).exact_text())
            .is_some_and(|(_, relative)| relative.starts_with("dav:"))
}

pub(crate) fn needs_fuse_fallback_in(from: &Path, error: &io::Error, mountinfo: &str) -> bool {
    if !fuse_fallback_errno(error) {
        return false;
    }
    match mount_type_in(from, mountinfo).as_deref() {
        Some("fuse.megafs") => error.raw_os_error() == Some(EINVAL),
        Some("fuse.rclone") => from
            .symlink_metadata()
            .map(|meta| meta.file_type().is_dir())
            .unwrap_or(false),
        _ => false,
    }
}

fn path_c(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains an interior NUL"))
}

#[cfg(test)]
#[path = "renamecompat_move_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "renamecompat_fallback_tests.rs"]
mod fallback_tests;
#[cfg(test)]
#[path = "renamecompat_noreplace_tests.rs"]
mod noreplace_tests;
#[cfg(test)]
#[path = "renamecompat_eperm_tests.rs"]
mod eperm_tests;
