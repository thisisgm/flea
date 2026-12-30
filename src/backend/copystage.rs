// A copied file or new folder takes its name only once whole, so no name holds a partial; see copysweep.rs for leftovers.
use crate::backend::renamecompat::{try_rename_noreplace, RenameFail};
use crate::backend::undo::{ItemIdentity, leafclaim::{self, Refused}};
use std::ffi::CString;
use std::fs::{File, Metadata};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub(crate) const PREFIX: &str = ".flea-part-";
// FUSE_SUPER_MAGIC: a daemon's rename may be refused, copied on the device or re-uploaded, so FUSE writes in place.
const FUSE_MAGIC: i64 = 0x65735546;
// ext4, XFS, Btrfs, tmpfs, F2FS and overlayfs: nothing but an edit or a rename moves a change time there, a close never does.
const STEADY: [i64; 6] = [0xEF53, 0x5846_5342, 0x9123_683E, 0x0102_1994, 0xF2F5_2010, 0x794C_7630];
// An inode with no name until linkat gives it one, so a kill or a crash leaves nothing behind.
pub(super) const O_TMPFILE: i32 = 0o20000000 | crate::oflags::O_DIRECTORY;
// What a filesystem without O_TMPFILE answers: EOPNOTSUPP, or EISDIR and EINVAL from a kernel older than the flag.
pub(super) const NO_TMPFILE: [i32; 3] = [95, 21, 22];
const AT_FDCWD: i32 = -100;
const AT_SYMLINK_FOLLOW: i32 = 0x400;
// A stale sibling at the next name (a dead process that had this pid) is passed over, a few times at most.
const NAME_TRIES: u32 = 8;
const EEXIST: i32 = 17;
const EINVAL: i32 = 22;
static NEXT: AtomicU64 = AtomicU64::new(0);
// The filesystem magics whose first O_TMPFILE create was refused; they stage through a named sibling from then on.
static NO_UNNAMED: Mutex<Vec<i64>> = Mutex::new(Vec::new());

unsafe extern "C" {
    fn linkat(olddirfd: i32, oldpath: *const std::ffi::c_char, newdirfd: i32, newpath: *const std::ffi::c_char, flags: i32) -> i32;
}

enum Held {
    InPlace,
    Sibling,
    // The folder, and the file in it as the native copy left it.
    PrivateDir(PathBuf, File, Option<ItemIdentity>),
    Unnamed,
}

// Where one file's bytes go: an unnamed inode, a hidden sibling, or the name itself where the copy writes in place.
pub(crate) struct Stage {
    at: PathBuf,
    held: Held,
    settles_on_close: bool,
    own_times: bool,
    steady: bool,
}

impl Stage {
    // Creates the file exclusively with the source's mode; inside a folder this copy staged, the folder hides it already.
    pub(crate) fn create(dst: &Path, magic: Option<i64>, mode: u32, inside: bool) -> io::Result<(Stage, File)> {
        let open = |at: &Path| std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(at);
        // Only a drive known to settle a file late excuses a changed length or date. An unknown one is judged as strictly as a local one.
        let own_times = magic.is_some_and(crate::backend::copymanifest::own_times);
        let steady = magic.is_none_or(|magic| STEADY.contains(&magic));
        if inside || !stages(magic) {
            return open(dst).map(|file| (Stage { at: dst.to_path_buf(), held: Held::InPlace, settles_on_close: magic == Some(FUSE_MAGIC), own_times, steady }, file));
        }
        let parent = dst.parent().unwrap_or(Path::new("/"));
        if let Some(file) = unnamed(parent, magic, mode)? {
            let at = crate::backend::copyfile::held_path(&file);
            return Ok((Stage { at, held: Held::Unnamed, settles_on_close: false, own_times, steady }, file));
        }
        let (at, file) = sibling(parent, open)?;
        Ok((Stage { at, held: Held::Sibling, settles_on_close: false, own_times, steady }, file))
    }

    // Wraps a file written inside a private 0700 .flea-part- folder (for example by a native gio download).
    pub(crate) fn existing_in_dir(dir: PathBuf, file: PathBuf, held: File, magic: Option<i64>) -> Stage {
        let own_times = magic.is_some_and(crate::backend::copymanifest::own_times);
        let made = file.symlink_metadata().ok().map(|meta| ItemIdentity::record(&meta));
        Stage { at: file, held: Held::PrivateDir(dir, held, made), settles_on_close: false, own_times, steady: false }
    }

    // The path that reaches the file: its name, its sibling's, or its own descriptor's /proc entry.
    pub(crate) fn at(&self) -> &Path {
        &self.at
    }

    // The hidden .flea-part- entry name in the destination folder, for partial-leftover journaling.
    pub(crate) fn sibling_leaf(&self) -> Option<&std::ffi::OsStr> {
        match &self.held {
            Held::PrivateDir(dir, ..) => dir.file_name(),
            Held::Sibling => self.at.file_name(),
            Held::InPlace | Held::Unnamed => None,
        }
    }

    // Whether the hidden entry is a folder around the file instead of the file itself.
    pub(crate) fn private_folder(&self) -> bool {
        matches!(self.held, Held::PrivateDir(..))
    }

    pub(super) fn settles_on_close(&self) -> bool {
        self.settles_on_close
    }

    // Whether the drive can give the file a date of its own once it is closed.
    pub(super) fn own_times(&self) -> bool {
        self.own_times
    }

    // Whether nothing but an edit can move the file's change time once it is written: it has its name already, and the drive is
    // one that sets no time of its own.
    pub(super) fn steady(&self) -> bool {
        self.steady && !self.staged()
    }

    pub(crate) fn staged(&self) -> bool {
        !matches!(self.held, Held::InPlace)
    }

    // linkat and the no-clobber rename both answer EEXIST for a name another writer took, as the exclusive create did.
    pub(crate) fn publish(&self, dst: &Path) -> Result<(), RenameFail> {
        let rename = || failed_publish().map_or_else(|| try_rename_noreplace(&self.at, dst), |e| Err(RenameFail::Hard(e)));
        match &self.held {
            Held::InPlace => Ok(()),
            Held::Unnamed => failed_publish().map_or_else(|| link(&self.at, dst), Err).map_err(RenameFail::Hard),
            Held::Sibling => rename(),
            Held::PrivateDir(dir, held, _) => {
                rename()?;
                let _ = clear_empty(dir, held);
                Ok(())
            }
        }
    }

    // An unnamed inode goes when its descriptor closes, so only a name needs removing. `made` is the file this copy wrote. The
    // answer is false when the name holds another item by now, which stays.
    pub(crate) fn discard(&self, made: Option<&Metadata>) -> io::Result<bool> {
        if matches!(self.held, Held::Unnamed) {
            return Ok(true);
        }
        #[cfg(test)]
        if let Some(errno) = FAIL_DISCARD.with(|v| v.take()) {
            return Err(io::Error::from_raw_os_error(errno));
        }
        let (dir, left) = match &self.held {
            Held::PrivateDir(dir, held, left) => (Some((dir, held)), left.clone()),
            _ => (None, None),
        };
        match self.at.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(now) => {
                // Without a look at the open file nothing tells it from another one.
                let made = made.map(ItemIdentity::record).or(left);
                let Some(made) = made.filter(|made| made.unchanged_for_move(&ItemIdentity::record(&now))) else {
                    return Ok(false);
                };
                match leafclaim::remove(&self.at, |claimed| made.unedited(claimed)) {
                    Ok(_) => {}
                    Err(Refused::Replaced) => return Ok(false),
                    Err(Refused::Io(e)) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(Refused::Io(e)) => return Err(e),
                    Err(error) => return Err(io::Error::other(error.to_string())),
                }
            }
        }
        if let Some((dir, held)) = dir {
            clear_empty(dir, held)?;
        }
        Ok(true)
    }
}

// The directory stays pinned until we can check it under a claimed name.
pub(crate) fn clear_empty(path: &Path, held: &File) -> io::Result<()> {
    let made = ItemIdentity::record(&held.metadata()?);
    match leafclaim::remove_with(path, |private| {
        let at = private.item();
        if !made.same_item(&ItemIdentity::record(&at.symlink_metadata()?)) {
            return Ok(false);
        }
        std::fs::remove_dir(at).map(|()| true)
    }) {
        Ok(_) => Ok(()),
        Err(Refused::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io::Error::other(error.to_string())),
    }
}

// A new folder and everything in it are built under a hidden sibling, renamed onto the name once whole.
pub(crate) struct Folder {
    at: PathBuf,
    staged: bool,
}

impl Folder {
    // Inside a folder this copy staged, or on a destination that writes in place, the folder takes its name at once.
    pub(crate) fn create(dst: &Path, mode: u32, inside: bool) -> io::Result<Folder> {
        let make = |at: &Path| std::fs::DirBuilder::new().mode(mode).create(at);
        let parent = dst.parent().unwrap_or(Path::new("/"));
        if inside || !stages(crate::backend::fsinfo::magic_of(parent)) {
            return make(dst).map(|()| Folder { at: dst.to_path_buf(), staged: false });
        }
        let (at, ()) = sibling(parent, make)?;
        Ok(Folder { at, staged: true })
    }

    pub(crate) fn at(&self) -> &Path {
        &self.at
    }

    pub(crate) fn staged(&self) -> bool {
        self.staged
    }

    pub(crate) fn publish(&self, dst: &Path) -> io::Result<()> {
        if !self.staged {
            return Ok(());
        }
        failed_publish().map_or_else(|| crate::backend::renamecompat::rename_noreplace(&self.at, dst), Err)
    }
}

pub(crate) fn stages(magic: Option<i64>) -> bool {
    #[cfg(test)]
    if IN_PLACE.with(|v| v.get()) {
        return false;
    }
    // A filesystem statfs could not name writes in place too, as before.
    magic.is_some_and(|m| m != FUSE_MAGIC)
}

// The first create on each filesystem is its probe, and a refusal is remembered for this process.
fn unnamed(parent: &Path, magic: Option<i64>, mode: u32) -> io::Result<Option<File>> {
    let magic = magic.unwrap_or_default();
    if NO_UNNAMED.lock().unwrap_or_else(|e| e.into_inner()).contains(&magic) {
        return Ok(None);
    }
    #[cfg(test)]
    UNNAMED_TRIES.with(|v| v.set(v.get() + 1));
    #[cfg(test)]
    let refused = REFUSE_UNNAMED.with(|v| v.get()).map(io::Error::from_raw_os_error);
    #[cfg(not(test))]
    let refused: Option<io::Error> = None;
    let opened = match refused {
        Some(e) => Err(e),
        None => std::fs::OpenOptions::new().write(true).mode(mode).custom_flags(O_TMPFILE).open(parent),
    };
    match opened {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.raw_os_error().is_some_and(|code| NO_TMPFILE.contains(&code)) => {
            NO_UNNAMED.lock().unwrap_or_else(|e| e.into_inner()).push(magic);
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

// Names an O_TMPFILE inode through its descriptor's /proc entry, the unprivileged form of linkat.
fn link(fd_path: &Path, dst: &Path) -> io::Result<()> {
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from_raw_os_error(EINVAL));
    let (from, to) = (c(fd_path)?, c(dst)?);
    if unsafe { linkat(AT_FDCWD, from.as_ptr(), AT_FDCWD, to.as_ptr(), AT_SYMLINK_FOLLOW) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn sibling<T>(parent: &Path, make: impl Fn(&Path) -> io::Result<T>) -> io::Result<(PathBuf, T)> {
    let mut tries = 0;
    loop {
        let at = parent.join(leaf(NEXT.fetch_add(1, Ordering::Relaxed)));
        match make(&at) {
            Ok(made) => return Ok((at, made)),
            Err(e) if e.raw_os_error() == Some(EEXIST) && tries < NAME_TRIES => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn next_leaf() -> String {
    leaf(NEXT.fetch_add(1, Ordering::Relaxed))
}

// Sample output: ".flea-part-3f2a9c1e-48211-7", the boot, this process and its seventh file or folder.
fn leaf(seq: u64) -> String {
    format!("{PREFIX}{}-{}-{seq}", boot(), std::process::id())
}

// Sample input: "3f2a9c1e-5b7d-4c1a-9e2f-0a1b2c3d4e5f\n" gives "3f2a9c1e"; a box without one still names its files uniquely by pid.
pub(crate) fn boot() -> &'static str {
    static BOOT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
        let hex: String = id.chars().filter(char::is_ascii_hexdigit).take(8).collect();
        if hex.len() == 8 { hex.to_ascii_lowercase() } else { "00000000".to_string() }
    });
    &BOOT
}

fn failed_publish() -> Option<io::Error> {
    #[cfg(test)]
    if let Some(errno) = FAIL_PUBLISH.with(|v| v.take()) {
        return Some(io::Error::from_raw_os_error(errno));
    }
    None
}

#[cfg(test)]
thread_local! {
    static IN_PLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_PUBLISH: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static FAIL_DISCARD: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static REFUSE_UNNAMED: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static UNNAMED_TRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// True makes every destination on this thread write in place, as a FUSE mount does.
#[cfg(test)]
pub(crate) fn test_in_place(on: bool) {
    IN_PLACE.with(|v| v.set(on));
}

// The next publish on this thread answers this errno instead of linking or renaming.
#[cfg(test)]
pub(crate) fn test_fail_publish(errno: Option<i32>) {
    FAIL_PUBLISH.with(|v| v.set(errno));
}

// The next discard on this thread answers this errno and leaves the sibling where it is.
#[cfg(test)]
pub(crate) fn test_fail_discard(errno: Option<i32>) {
    FAIL_DISCARD.with(|v| v.set(errno));
}

// Every O_TMPFILE create on this thread answers this errno, as vfat (EOPNOTSUPP) does.
#[cfg(test)]
pub(crate) fn test_refuse_unnamed(errno: Option<i32>) {
    REFUSE_UNNAMED.with(|v| v.set(errno));
}

// The O_TMPFILE creates this thread tried since the last read.
#[cfg(test)]
pub(crate) fn test_take_unnamed_tries() -> usize {
    UNNAMED_TRIES.with(|v| v.replace(0))
}

#[cfg(test)]
pub(crate) fn test_leaf_for(pid: u32, seq: u64) -> String {
    format!("{PREFIX}{}-{pid}-{seq}", boot())
}
