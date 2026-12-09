//! The one raw statx(2) call every stat that must never mount an automount point goes through.
use std::ffi::{c_char, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub(super) const AT_FDCWD: i32 = -100;
pub(super) const AT_SYMLINK_NOFOLLOW: i32 = 0x100;
pub(super) const AT_NO_AUTOMOUNT: i32 = 0x800;
pub(super) const AT_EMPTY_PATH: i32 = 0x1000;
pub(super) const AT_STATX_DONT_SYNC: i32 = 0x4000;
pub(super) const STATX_BTIME: u32 = 0x800;
pub(super) const STATX_LEN: usize = 256;
// Every field std's Metadata asks for (STATX_ALL), so a row reads what symlink_metadata read.
const STATX_ROW: u32 = 0xfff;
const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;
const S_IFLNK: u32 = 0o120000;
// Byte offsets into struct statx from include/uapi/linux/stat.h, identical on x86_64 and arm64.
const STX_MODE: usize = 28;
const STX_INO: usize = 32;
const STX_SIZE: usize = 40;
const STX_CTIME: usize = 96;
const STX_MTIME: usize = 112;
const STX_DEV_MAJOR: usize = 136;
const STX_DEV_MINOR: usize = 140;
// Byte offset of tv_nsec within struct statx_timestamp.
const TS_NSEC: usize = 8;

#[repr(C, align(8))]
pub(super) struct Statx(pub(super) [u8; STATX_LEN]);
extern "C" {
    fn statx(fd: i32, path: *const c_char, flags: i32, mask: u32, out: *mut Statx) -> i32;
}

pub(super) fn call(fd: i32, path: &CStr, flags: i32, mask: u32) -> Option<Statx> {
    call_with(fd, path, flags, mask, |fd, path, flags, mask, out| {
        // The path and output stay live for the call and Statx has the Linux layout on both supported architectures.
        unsafe { statx(fd, path, flags, mask, out) }
    })
}

// AT_NO_AUTOMOUNT is added here and never left to a caller, so no stat through this call mounts its final component.
pub(super) fn call_with(
    fd: i32,
    path: &CStr,
    flags: i32,
    mask: u32,
    syscall: impl FnOnce(i32, *const c_char, i32, u32, *mut Statx) -> i32,
) -> Option<Statx> {
    let flags = flags | AT_NO_AUTOMOUNT;
    #[cfg(test)]
    calls::record(path, flags);
    let mut out = Statx([0; STATX_LEN]);
    (syscall(fd, path.as_ptr(), flags, mask, &mut out) == 0).then_some(out)
}

// glibc's makedev over the buffer's device numbers, the st_dev std reports for the same call.
pub(super) fn device(bytes: &[u8; STATX_LEN]) -> u64 {
    let major = u32_at(bytes, STX_DEV_MAJOR) as u64;
    let minor = u32_at(bytes, STX_DEV_MINOR) as u64;
    ((major & 0xfff) << 8)
        | ((major & 0xffff_f000) << 32)
        | (minor & 0xff)
        | ((minor & 0xffff_ff00) << 12)
}

fn u32_at(bytes: &[u8; STATX_LEN], at: usize) -> u32 {
    u32::from_ne_bytes(std::array::from_fn(|i| bytes[at + i]))
}

fn u64_at(bytes: &[u8; STATX_LEN], at: usize) -> u64 {
    u64::from_ne_bytes(std::array::from_fn(|i| bytes[at + i]))
}

// The facts a listing row reads, decoded the way std's Metadata decodes the same buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mode: u32,
    pub mtime: (i64, i64),
    pub ctime: (i64, i64),
    pub birth: Option<i64>,
}

impl Facts {
    pub fn is_dir(&self) -> bool {
        self.mode & S_IFMT == S_IFDIR
    }

    pub fn is_symlink(&self) -> bool {
        self.mode & S_IFMT == S_IFLNK
    }
}

// The entry itself, as lstat sees it: an automount point answers as its own folder and stays unmounted.
pub(crate) fn entry(path: &Path) -> Option<Facts> {
    facts(path, AT_SYMLINK_NOFOLLOW)
}

// Through the symlink, as stat sees it; the final component is never mounted, the way stat(2) itself behaves.
pub(crate) fn target(path: &Path) -> Option<Facts> {
    facts(path, 0)
}

// Flags 0 is AT_STATX_SYNC_AS_STAT, the sync std passes, so a network share answers as fresh as before.
fn facts(path: &Path, flags: i32) -> Option<Facts> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    call(AT_FDCWD, &path, flags, STATX_ROW).map(|out| decode(&out.0))
}

// Sample input: the 256-byte buffer statx(2) filled. Like std, only the birth time is gated on the returned mask.
fn decode(bytes: &[u8; STATX_LEN]) -> Facts {
    let time = |at: usize| (u64_at(bytes, at) as i64, u32_at(bytes, at + TS_NSEC) as i64);
    Facts {
        dev: device(bytes),
        ino: u64_at(bytes, STX_INO),
        size: u64_at(bytes, STX_SIZE),
        mode: u16::from_ne_bytes([bytes[STX_MODE], bytes[STX_MODE + 1]]) as u32,
        mtime: time(STX_MTIME),
        ctime: time(STX_CTIME),
        birth: super::birthtime::decode(bytes).map(|(seconds, _)| seconds),
    }
}

#[cfg(test)]
#[path = "statx_tests.rs"]
mod tests;

// Test-only record of the flags each call below a watched folder carried, so a test pins every row-stat site.
#[cfg(test)]
pub(crate) mod calls {
    use std::ffi::CStr;
    use std::sync::Mutex;

    // Each watched folder prefix with the (path, flags) of every call made below it.
    type Calls = Vec<(Vec<u8>, i32)>;
    static WATCHED: Mutex<Vec<(Vec<u8>, Calls)>> = Mutex::new(Vec::new());

    pub struct Watch(Vec<u8>);

    pub fn watch(folder: &std::path::Path) -> Watch {
        use std::os::unix::ffi::OsStrExt;
        let mut prefix = folder.as_os_str().as_bytes().to_vec();
        prefix.push(b'/');
        WATCHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((prefix.clone(), Vec::new()));
        Watch(prefix)
    }

    impl Watch {
        // The flags of every call made for one entry of the watched folder, in call order.
        pub fn flags_for(&self, name: &str) -> Vec<i32> {
            let mut path = self.0.clone();
            path.extend_from_slice(name.as_bytes());
            let watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
            let calls = watched
                .iter()
                .filter(|(p, _)| *p == self.0)
                .flat_map(|(_, c)| c.iter());
            calls
                .filter(|(p, _)| *p == path)
                .map(|(_, flags)| *flags)
                .collect()
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            WATCHED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(p, _)| *p != self.0);
        }
    }

    pub(super) fn record(path: &CStr, flags: i32) {
        let path = path.to_bytes();
        let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        for (_, calls) in watched.iter_mut().filter(|(p, _)| path.starts_with(p)) {
            calls.push((path.to_vec(), flags));
        }
    }
}
