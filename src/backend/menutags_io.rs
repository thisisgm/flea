//! A menu's xattrs stay attached to an identity-checked Linux O_PATH descriptor.
use super::{menu_actions::Selected, tags};
use crate::{error::FleaError, oflags::O_NOFOLLOW};
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs::{File, Metadata, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

const O_PATH: i32 = 0o10000000;
const ENODATA: i32 = 61;
const FILE_TYPE: u32 = 0o170000;

unsafe extern "C" {
    fn getxattr(path: *const c_char, name: *const c_char, value: *mut c_void, size: usize)
        -> isize;
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        flags: c_int,
    ) -> c_int;
    fn removexattr(path: *const c_char, name: *const c_char) -> c_int;
}

// Identity proof remembered when dropping an O_PATH handle between capture and write.
#[derive(Clone, Copy)]
pub(super) struct PinIdentity {
    dev: u64,
    ino: u64,
    kind: u32,
    born: Option<(u64, u32)>,
    generation: Option<u64>,
}

impl PinIdentity {
    pub(super) fn record(meta: &Metadata, generation: Option<u64>) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            kind: meta.mode() & FILE_TYPE,
            born: super::permissions::born_of(meta),
            generation,
        }
    }

    pub(super) fn dev(&self) -> u64 { self.dev }
    pub(super) fn ino(&self) -> u64 { self.ino }
    pub(super) fn born(&self) -> Option<(u64, u32)> { self.born }
    pub(super) fn generation(&self) -> Option<u64> { self.generation }
}

pub(super) struct Pinned {
    file: File,
    path: PathBuf,
    descriptor: CString,
}

fn open_opath(item: &Selected) -> Result<(File, Metadata), String> {
    let file = match OpenOptions::new().read(true).custom_flags(O_PATH | O_NOFOLLOW).open(&item.path) {
        Ok(file) => file,
        Err(error) => {
            item.current()?;
            return Err(crate::error::io_message(&error));
        }
    };
    let meta = file.metadata().map_err(|error| crate::error::io_message(&error))?;
    Ok((file, meta))
}

impl Pinned {
    fn wrap(file: File, item: &Selected) -> Self {
        // O_PATH accepts mode 0000; following its proc descriptor operates on that held inode.
        let descriptor = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).unwrap();
        Self { file, path: item.path.clone(), descriptor }
    }

    pub(super) fn open(item: &Selected) -> Result<Self, String> {
        Self::open_meta(item).map(|(pin, _)| pin)
    }

    pub(super) fn open_meta(item: &Selected) -> Result<(Self, Metadata), String> {
        let (file, meta) = open_opath(item)?;
        if !item.is(&meta)
            || item.retry_identity().is_some_and(|expected| {
                !expected.same_item(&super::undo::ItemIdentity::record(&meta))
            })
        {
            return Err("Selected item changed; reopen the menu.".into());
        }
        Ok((Self::wrap(file, item), meta))
    }

    pub(super) fn reopen(item: &Selected, expected: &PinIdentity) -> Result<Self, String> {
        let (file, meta) = open_opath(item)?;
        if meta.dev() != expected.dev
            || meta.ino() != expected.ino
            || meta.mode() & FILE_TYPE != expected.kind
            || super::permissions::born_of(&meta) != expected.born
            || super::filegen::of_fd(&file) != expected.generation
            || item.retry_identity().is_some_and(|retry| {
                !retry.same_item(&super::undo::ItemIdentity::record(&meta))
            })
        {
            return Err("Selected item changed; reopen the menu.".into());
        }
        Ok(Self::wrap(file, item))
    }

    pub(super) fn metadata(&self) -> std::io::Result<Metadata> { self.file.metadata() }
    pub(super) fn generation(&self) -> Option<u64> { super::filegen::of_fd(&self.file) }

    fn io_error(&self, component: &str, err: &std::io::Error) -> FleaError {
        crate::error::from_io(component, &self.path.to_string_lossy(), err)
    }

    fn error(&self, component: &str) -> FleaError {
        self.io_error(component, &std::io::Error::last_os_error())
    }

    pub(super) fn read_raw_checked(&self) -> Result<Option<Vec<u8>>, (FleaError, bool)> {
        tags::read_value(
            |value| {
                // SAFETY: descriptor and ATTR are NUL-terminated; kernel writes at most value.len() bytes (0 asks for size).
                let got = unsafe {
                    getxattr(
                        self.descriptor.as_ptr(),
                        tags::ATTR.as_ptr(),
                        value.as_mut_ptr().cast(),
                        value.len(),
                    )
                };
                usize::try_from(got)
                    .map_err(|_| std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
            },
            <[u8]>::to_vec,
        )
        .map_err(|why| match why {
            tags::Unread::Code(code) => (
                self.io_error("tags", &std::io::Error::from_raw_os_error(code)),
                code == tags::ENOTSUP,
            ),
            tags::Unread::TooLarge => (
                FleaError {
                    where_: "tags".into(),
                    path: self.path.to_string_lossy().into_owned(),
                    msg: "the stored tags are too large to read".into(),
                },
                false,
            ),
            tags::Unread::Name => (
                FleaError {
                    where_: "tags".into(),
                    path: flea::bytename::path_text(&self.path).into_owned(),
                    msg: "the file name cannot be represented".into(),
                },
                false,
            ),
        })
    }

    pub(super) fn read_raw(&self) -> Result<Option<Vec<u8>>, FleaError> {
        self.read_raw_checked().map_err(|(error, _)| error)
    }

    pub(super) fn read_names(&self) -> Vec<String> {
        #[cfg(test)]
        super::tagreadprobe::observe(&self.path);
        if self.metadata().is_ok_and(|meta| meta.is_symlink()) {
            return Vec::new();
        }
        self.read_raw().ok().flatten().map(|raw| tags::parse(&raw)).unwrap_or_default()
    }

    pub(super) fn restore(&self, raw: &Option<Vec<u8>>) -> Result<(), FleaError> {
        // SAFETY: descriptor and ATTR are NUL-terminated; bytes slice is readable for its length.
        let result = match raw {
            Some(bytes) => unsafe {
                setxattr(self.descriptor.as_ptr(), tags::ATTR.as_ptr(), bytes.as_ptr().cast(), bytes.len(), 0)
            },
            None => unsafe { removexattr(self.descriptor.as_ptr(), tags::ATTR.as_ptr()) },
        };
        if result == 0
            || (raw.is_none() && std::io::Error::last_os_error().raw_os_error() == Some(ENODATA))
        {
            Ok(())
        } else {
            Err(self.error("settags"))
        }
    }

    pub(super) fn write_names(&self, names: &[String]) -> Result<(), FleaError> {
        self.restore(&(!names.is_empty()).then(|| tags::join(names)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn ey379_pinned_tag_read_keeps_the_captured_inode_after_path_replacement() {
        let d = TestDir::new("menu-tags-read-swap");
        let path = d.file("selected.txt", "original");
        tags::write_names(&path, &["Red".into()]).unwrap();
        let selected = Selected::inspect(&path.to_string_lossy()).unwrap();
        let pin = Pinned::open(&selected).unwrap();
        std::fs::rename(&path, d.join("original.txt")).unwrap();
        std::fs::write(&path, "replacement").unwrap();
        tags::write_names(&path, &["Blue".into()]).unwrap();
        assert_eq!(pin.read_names(), ["Red"]);
        assert_eq!(tags::read(&path).unwrap(), ["Blue"]);
    }

    #[test]
    fn reopen_refuses_any_identity_field_difference() {
        let d = TestDir::new("menu-tags-reopen-identity");
        let path = d.file("a.txt", "body");
        let selected = Selected::inspect(&path.to_string_lossy()).unwrap();
        let (pin, meta) = Pinned::open_meta(&selected).unwrap();
        let base = PinIdentity::record(&meta, pin.generation());
        drop(pin);
        assert!(Pinned::reopen(&selected, &base).is_ok());

        let cases = [
            PinIdentity { dev: base.dev ^ 1, ..base },
            PinIdentity { ino: base.ino ^ 1, ..base },
            PinIdentity { kind: 0o040000, ..base },
            PinIdentity { born: Some((0, 1)), ..base },
            PinIdentity { generation: Some(base.generation.unwrap_or(0) ^ 1), ..base },
        ];
        for bad in cases {
            let err = Pinned::reopen(&selected, &bad).err().expect("must refuse");
            assert_eq!(err, "Selected item changed; reopen the menu.");
        }
    }

    #[test]
    fn read_raw_checked_reads_values_larger_than_stack_buffer() {
        let d = TestDir::new("menu-tags-large-value");
        let path = d.file("big.txt", "body");
        let big = vec![b'a'; 512];
        tags::restore(&path, &Some(big.clone())).unwrap();
        let selected = Selected::inspect(&path.to_string_lossy()).unwrap();
        let pin = Pinned::open(&selected).unwrap();
        assert_eq!(pin.read_raw_checked().unwrap(), Some(big));
    }
}
