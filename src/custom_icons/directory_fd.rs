use std::{
    ffi::{CStr, CString},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::fs::OpenOptionsExt,
    },
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) const LIMIT: u64 = 4096;
const NAME: &CStr = c".directory";
const DEFAULT_MODE: libc::mode_t = 0o644;

#[derive(PartialEq, Eq)]
struct Identity {
    version: Version,
    ctime: libc::time_t,
    ctime_ns: libc::c_long,
}

#[derive(PartialEq, Eq)]
struct Version {
    dev: libc::dev_t,
    ino: libc::ino_t,
    size: libc::off_t,
    mtime: libc::time_t,
    mtime_ns: libc::c_long,
}

impl From<libc::stat> for Identity {
    fn from(stat: libc::stat) -> Self {
        Self {
            version: Version {
                dev: stat.st_dev,
                ino: stat.st_ino,
                size: stat.st_size,
                mtime: stat.st_mtime,
                mtime_ns: stat.st_mtime_nsec,
            },
            ctime: stat.st_ctime,
            ctime_ns: stat.st_ctime_nsec,
        }
    }
}

pub(super) struct Snapshot {
    pub(super) body: String,
    mode: libc::mode_t,
    identity: Option<Identity>,
}

pub(super) fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn open_at(dir: RawFd, name: &CStr, flags: i32, mode: libc::mode_t) -> io::Result<File> {
    // SAFETY: dir is borrowed from an open File and name is a live C string.
    let fd = unsafe { libc::openat(dir, name.as_ptr(), flags | libc::O_CLOEXEC, mode) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a new owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn stat(call: impl FnOnce(*mut libc::stat) -> libc::c_int) -> io::Result<libc::stat> {
    let mut info = MaybeUninit::uninit();
    if call(info.as_mut_ptr()) != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful stat initialized the structure.
    Ok(unsafe { info.assume_init() })
}

fn oversized() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "oversized .directory")
}

pub(super) fn read(dir: &File) -> io::Result<Snapshot> {
    match read_regular(dir.as_raw_fd(), NAME)? {
        Some((identity, mode, body)) => Ok(Snapshot {
            body,
            mode,
            identity: Some(identity),
        }),
        None => Ok(Snapshot {
            body: String::new(),
            mode: DEFAULT_MODE,
            identity: None,
        }),
    }
}

fn read_regular(dir: RawFd, name: &CStr) -> io::Result<Option<(Identity, libc::mode_t, String)>> {
    let file = match open_at(
        dir,
        name,
        libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW,
        0,
    ) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // SAFETY: file is open and stat supplies writable storage for the result.
    let info = stat(|out| unsafe { libc::fstat(file.as_raw_fd(), out) })?;
    if info.st_mode & libc::S_IFMT != libc::S_IFREG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            ".directory is not a regular file",
        ));
    }
    let mut body = String::new();
    if info.st_size as u64 > LIMIT || file.take(LIMIT + 1).read_to_string(&mut body)? as u64 > LIMIT
    {
        return Err(oversized());
    }
    Ok(Some((info.into(), info.st_mode & 0o777, body)))
}

pub(super) fn replace(dir: &File, before: Snapshot, body: &str) -> io::Result<()> {
    if body == before.body {
        return Ok(());
    }
    if body.len() as u64 > LIMIT {
        return Err(oversized());
    }
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temp = CString::new(format!(".flea-icon-{}-{id}.tmp", std::process::id()))
        .map_err(io::Error::other)?;
    let dir = dir.as_raw_fd();
    let mut file = open_at(
        dir,
        &temp,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW,
        before.mode,
    )?;
    let outcome = stage(&mut file, body).and_then(|staged| {
        let published = publish(dir, &temp, before.identity.as_ref(), &before.body)?;
        Ok((staged, published))
    });
    let (staged, published) = match outcome {
        Ok(result) => result,
        Err(error) => {
            if file_identity(&file).is_ok_and(|staged| has_version(dir, &temp, &staged.version)) {
                unlink(dir, &temp);
            }
            return Err(error);
        }
    };
    match (before.identity, published) {
        (Some(before_id), Published::Exchanged) => {
            finish_exchange(dir, &temp, &before_id.version, &before.body, &staged)
        }
        _ => Ok(()),
    }
}

enum Published {
    Exchanged,
    Replaced,
}

fn unsupported_flag(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
    )
}

fn publish(
    dir: RawFd,
    temp: &CStr,
    before: Option<&Identity>,
    before_body: &str,
) -> io::Result<Published> {
    if identity_at(dir, NAME)?.as_ref() != before {
        return Err(changed());
    }
    #[cfg(test)]
    publication_hook(Exchange::Before);
    let flags = if before.is_some() {
        libc::RENAME_EXCHANGE
    } else {
        libc::RENAME_NOREPLACE
    };
    match rename(dir, temp, flags) {
        Ok(()) => Ok(if before.is_some() {
            Published::Exchanged
        } else {
            Published::Replaced
        }),
        Err(error) if unsupported_flag(&error) => {
            // Filesystems such as exFAT and ntfs3 reject renameat2 flags; re-check bytes before plain renameat.
            match before {
                Some(expected) => match read_regular(dir, NAME)? {
                    Some((found, _, bytes)) if &found == expected && bytes == before_body => {}
                    _ => return Err(changed()),
                },
                None if identity_at(dir, NAME)?.is_some() => return Err(changed()),
                None => {}
            }
            rename(dir, temp, 0)?;
            Ok(Published::Replaced)
        }
        Err(error) => Err(match error.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound => changed(),
            _ => error,
        }),
    }
}

fn finish_exchange(
    dir: RawFd,
    temp: &CStr,
    before: &Version,
    before_body: &str,
    staged: &Version,
) -> io::Result<()> {
    #[cfg(test)]
    publication_hook(Exchange::After);
    // Verify displaced contents too so equal-length same-mtime in-place writes are never discarded.
    if matches!(
        read_regular(dir, temp),
        Ok(Some((found, _, bytes))) if &found.version == before && bytes == before_body
    ) {
        unlink(dir, temp);
        return Ok(());
    }
    if has_version(dir, NAME, staged)
        && rename(dir, temp, libc::RENAME_EXCHANGE).is_ok()
        && has_version(dir, temp, staged)
    {
        unlink(dir, temp);
        return Err(changed());
    }
    Err(io::Error::other(format!(
        ".directory changed during the icon edit; displaced entry retained at {}",
        temp.to_string_lossy()
    )))
}

fn stage(file: &mut File, body: &str) -> io::Result<Version> {
    file.write_all(body.as_bytes())?;
    file.sync_all()?;
    Ok(file_identity(file)?.version)
}

fn file_identity(file: &File) -> io::Result<Identity> {
    // SAFETY: file is open and stat supplies writable storage.
    stat(|out| unsafe { libc::fstat(file.as_raw_fd(), out) }).map(Identity::from)
}

fn changed() -> io::Error {
    io::Error::other(".directory changed during the icon edit")
}

fn rename(dir: RawFd, temp: &CStr, flags: libc::c_uint) -> io::Result<()> {
    // SAFETY: dir stays open and both names are live C strings.
    if unsafe { libc::renameat2(dir, temp.as_ptr(), dir, NAME.as_ptr(), flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn unlink(dir: RawFd, name: &CStr) {
    // SAFETY: dir stays open and name is a live C string.
    unsafe { libc::unlinkat(dir, name.as_ptr(), 0) };
}

fn has_version(dir: RawFd, name: &CStr, version: &Version) -> bool {
    // Linux updates ctime on exchange; the inode, size and mtime still identify the displaced version.
    matches!(identity_at(dir, name), Ok(Some(found)) if &found.version == version)
}

fn identity_at(dir: RawFd, name: &CStr) -> io::Result<Option<Identity>> {
    // SAFETY: dir stays open, name is a live C string and stat supplies writable storage.
    match stat(|out| unsafe { libc::fstatat(dir, name.as_ptr(), out, libc::AT_SYMLINK_NOFOLLOW) }) {
        Ok(info) => Ok(Some(info.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Exchange {
    Before,
    After,
}

#[cfg(test)]
type Hook = Box<dyn FnMut(Exchange)>;

#[cfg(test)]
thread_local! {
    static PUBLICATION_HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn with_publication_hook<T>(
    hook: impl FnMut(Exchange) + 'static,
    operation: impl FnOnce() -> T,
) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            PUBLICATION_HOOK.with_borrow_mut(|entry| *entry = None);
        }
    }
    PUBLICATION_HOOK.with_borrow_mut(|entry| *entry = Some(Box::new(hook)));
    let _reset = Reset;
    operation()
}

#[cfg(test)]
fn publication_hook(phase: Exchange) {
    PUBLICATION_HOOK.with_borrow_mut(|entry| {
        if let Some(hook) = entry {
            hook(phase);
        }
    });
}
