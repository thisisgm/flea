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
    dev: libc::dev_t,
    ino: libc::ino_t,
    size: libc::off_t,
    mtime: libc::time_t,
    mtime_ns: libc::c_long,
    ctime: libc::time_t,
    ctime_ns: libc::c_long,
}

impl From<libc::stat> for Identity {
    fn from(stat: libc::stat) -> Self {
        Self {
            dev: stat.st_dev,
            ino: stat.st_ino,
            size: stat.st_size,
            mtime: stat.st_mtime,
            mtime_ns: stat.st_mtime_nsec,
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
    let file = match open_at(
        dir.as_raw_fd(),
        NAME,
        libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW,
        0,
    ) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Snapshot {
                body: String::new(),
                mode: DEFAULT_MODE,
                identity: None,
            });
        }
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
    Ok(Snapshot {
        body,
        mode: info.st_mode & 0o777,
        identity: Some(info.into()),
    })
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
    let result = (|| {
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        if current(dir)? != before.identity {
            return Err(changed());
        }
        publish(dir, &temp, before.identity.is_none())
    })();
    if result.is_err() {
        // SAFETY: dir stays open and temp names the file this call created.
        unsafe { libc::unlinkat(dir, temp.as_ptr(), 0) };
    }
    result
}

fn changed() -> io::Error {
    io::Error::other(".directory changed during the icon edit")
}

fn publish(dir: RawFd, temp: &CStr, absent: bool) -> io::Result<()> {
    // SAFETY: dir stays open and both names are live C strings.
    let renamed = unsafe {
        if absent {
            libc::renameat2(
                dir,
                temp.as_ptr(),
                dir,
                NAME.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } else {
            libc::renameat(dir, temp.as_ptr(), dir, NAME.as_ptr())
        }
    };
    if renamed == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if absent && error.kind() == io::ErrorKind::AlreadyExists {
        return Err(changed());
    }
    Err(error)
}

fn current(dir: RawFd) -> io::Result<Option<Identity>> {
    // SAFETY: dir stays open, NAME is static and stat supplies writable storage.
    match stat(|out| unsafe { libc::fstatat(dir, NAME.as_ptr(), out, libc::AT_SYMLINK_NOFOLLOW) }) {
        Ok(info) => Ok(Some(info.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
