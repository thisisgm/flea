use super::{ahead::Ahead, kernel, At};
use crate::backend::archivefree::format_size;
use crate::backend::fsinfo::{self, Info};
use std::collections::HashMap;
use std::time::{Duration, Instant};

// Linux statfs magic for vfat, whose files hold at most 4 GiB minus one byte; see linux/magic.h.
pub(super) const VFAT_MAGIC: i64 = 0x4D44;
// A file of 4 GiB or more never starts onto vfat.
pub(super) const FOUR_GIB: u64 = 4 * 1024 * 1024 * 1024;
// A file the destination cannot hold is refused before a byte is written; otherwise the magic decides the staging.
pub(super) fn precheck(
    dst: At,
    size: u64,
    cache: Option<(&mut Space, u64, bool)>,
) -> Result<Option<i64>, String> {
    let name = dst
        .named
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    #[cfg(test)]
    if let Some((free, blocks, magic)) = TEST_PRECHECK.with(|v| *v.borrow()) {
        return refuse_for_size(&name, magic, free, blocks, size).map_or(Ok(magic), Err);
    }
    // The held path, since inside a staged folder the named parent does not exist until the folder is renamed.
    let parent = dst.at.parent().unwrap_or(dst.at);
    let (fresh, magic);
    let info = if let Some((cache, dev, durable)) = cache {
        let (info, kind) = cache.read(parent, dev, size, durable);
        magic = kind;
        info
    } else {
        (fresh, magic) = fsinfo::read_with_magic(parent);
        fresh.as_ref()
    };
    let (free, blocks) = info.map(|i| (i.free, i.blocks)).unwrap_or((u64::MAX, 1));
    refuse_for_size(&name, magic, free, blocks, size).map_or(Ok(magic), Err)
}

// Sample input: test_set_precheck(Some(0), Some(0), None) makes the next precheck see unknown room.
#[cfg(test)]
thread_local! {
    static TEST_PRECHECK: std::cell::RefCell<Option<(u64, u64, Option<i64>)>> = const { std::cell::RefCell::new(None) };
}

// A test injects the free figure precheck sees, so copy_any reaches the room refusal with no mount.
#[cfg(test)]
pub fn test_set_precheck(free: Option<u64>, blocks: Option<u64>, magic: Option<i64>) {
    TEST_PRECHECK.with(|v| *v.borrow_mut() = free.map(|f| (f, blocks.unwrap_or(1), magic)));
}

pub(super) const TOO_BIG: &str = "a file of 4 GiB or more does not fit on a FAT32 drive";

// Sample input: ("a.iso", Some(0x4D44), free, 1, 4 GiB) refuses, ("a.iso", Some(ext4), free, 1, 4 GiB) passes.
pub(super) fn refuse_for_size(
    name: &str,
    magic: Option<i64>,
    free: u64,
    blocks: u64,
    size: u64,
) -> Option<String> {
    if magic == Some(VFAT_MAGIC) && size >= FOUR_GIB {
        return Some(TOO_BIG.to_string());
    }
    // A zero-block statfs reports unknown room, so a gvfs mount that omits free never refuses.
    if blocks == 0 {
        return None;
    }
    if size > free {
        return Some(format!(
            "{name} needs {}, and the drive has {} free.",
            format_size(size),
            format_size(free)
        ));
    }
    None
}

// What one request learned of the file systems it copies between, carried from file to file in Durability.
#[derive(Default)]
pub(crate) struct Learned {
    pub(super) space: Space,
    pub(super) source: Option<SourceFs>,
    // The device of the folder the request's own files land in.
    pub(crate) dest_dev: Option<u64>,
    // The servers that refused a file's tags, and whether that answer holds for all of their files.
    pub(super) no_tags: HashMap<u64, bool>,
    // The server that refused a file's time.
    pub(super) no_times: Option<u64>,
    pub(super) ahead: Ahead,
}

impl Learned {
    // A move copies file by file, and only a server has a round trip to share.
    pub(crate) fn ahead(&mut self, moving: bool) -> Option<&mut Ahead> {
        let server = |fs: SourceFs| kernel::server(fs.magic, fs.dev);
        (!moving && self.source.is_none_or(server)).then_some(&mut self.ahead)
    }
}

// A walk shares one space reading across directories on the same device.
const REFRESH_BYTES: u64 = 32 * 1024 * 1024;
const REFRESH_AFTER: Duration = Duration::from_secs(1);
// A server's answer costs a round trip or more, about half a second on a desktop SMB mount.
const SERVER_REFRESH_AFTER: Duration = Duration::from_secs(5);
// Conservative 4 KiB allocation granularity so tiny files never underestimate disk consumption.
const ALLOC_UNIT: u64 = 4096;

#[derive(Default)]
pub(super) struct Space(Option<Sample>);

struct Sample {
    dev: u64,
    at: Instant,
    written: u64,
    info: Option<Info>,
    magic: Option<i64>,
}

impl Space {
    fn read(
        &mut self,
        parent: &std::path::Path,
        dev: u64,
        size: u64,
        durable: bool,
    ) -> (Option<&Info>, Option<i64>) {
        let refresh = self.0.as_ref().is_none_or(|s| {
            // A removable disk is asked for every file: its clusters can be larger than ALLOC_UNIT, and the answer is cheap.
            let after = if kernel::server(s.magic, dev) {
                SERVER_REFRESH_AFTER
            } else if durable || !kernel::local(s.magic) {
                Duration::ZERO
            } else {
                REFRESH_AFTER
            };
            dev != s.dev
                || s.written >= REFRESH_BYTES
                || s.at.elapsed() >= after
                || s.info
                    .as_ref()
                    .is_some_and(|i| i.blocks > 0 && (size > i.free || i.free <= REFRESH_BYTES))
        });
        if refresh {
            let (info, magic) = fsinfo::read_with_magic(parent);
            self.0 = Some(Sample {
                dev,
                at: Instant::now(),
                written: 0,
                info,
                magic,
            });
        }
        self.0
            .as_ref()
            .map_or((None, None), |s| (s.info.as_ref(), s.magic))
    }

    pub(super) fn charge(&mut self, bytes: u64) {
        let charged = bytes.max(1).div_ceil(ALLOC_UNIT).saturating_mul(ALLOC_UNIT);
        if let Some(sample) = &mut self.0 {
            sample.written = sample.written.saturating_add(charged);
            if let Some(info) = &mut sample.info {
                info.free = info.free.saturating_sub(charged);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SourceFs {
    pub(super) dev: u64,
    pub(super) magic: Option<i64>,
}

impl SourceFs {
    pub(super) fn read(file: &std::fs::File, dev: u64, parent: Option<Self>) -> Self {
        let magic = match parent {
            Some(parent) if dev == parent.dev && parent.magic.is_some() => parent.magic,
            _ => fsinfo::magic_of(&super::held_path(file)),
        };
        Self { dev, magic }
    }

    pub(super) fn magic(self) -> Option<i64> {
        self.magic
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::fs::File;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn a_device_boundary_refreshes_both_source_magic_and_destination_space() {
        let dir = TestDir::new("copy-fs-boundary");
        let path = dir.dir("source");
        let held = File::open(&path).unwrap();
        let dev = held.metadata().unwrap().dev();
        let ext4 = SourceFs {
            dev: dev.wrapping_add(1),
            magic: Some(0xEF53),
        };
        fsinfo::test_reset_statfs();
        let first = SourceFs::read(&held, dev, Some(ext4));
        assert_eq!(fsinfo::statfs_calls(), 1);
        assert_eq!(
            SourceFs::read(&held, dev, Some(first)).magic(),
            first.magic()
        );
        assert_eq!(fsinfo::statfs_calls(), 1);

        let mut space = Space::default();
        space.read(&path, dev, 0, false);
        space.read(&path, dev, 0, false);
        assert_eq!(fsinfo::statfs_calls(), 2);
        space.read(&path, ext4.dev, 0, false);
        assert_eq!(fsinfo::statfs_calls(), 3);
        space.charge(REFRESH_BYTES);
        space.read(&path, ext4.dev, 0, false);
        assert_eq!(fsinfo::statfs_calls(), 4);
    }

    #[test]
    fn tiny_files_charge_block_granularity_and_refresh_near_exhaustion() {
        let dir = TestDir::new("copy-fs-tight");
        let path = dir.dir("dest");
        let dev = File::open(&path).unwrap().metadata().unwrap().dev();
        let mut space = Space(Some(Sample {
            dev,
            at: Instant::now(),
            written: 0,
            info: Some(Info {
                name: String::new(),
                free: 8192,
                blocks: 4,
            }),
            magic: Some(0x0102_1994),
        }));
        space.charge(1);
        assert_eq!(space.0.as_ref().unwrap().info.as_ref().unwrap().free, 4096);
        fsinfo::test_reset_statfs();
        // A 5120-byte file after a 1-byte file on an 8192-byte tmpfs must trigger a fresh statfs.
        space.read(&path, dev, 5120, false);
        assert_eq!(fsinfo::statfs_calls(), 1);

        // With plenty of free room (> REFRESH_BYTES), tiny files still batch without extra statfs.
        let mut roomy = Space(Some(Sample {
            dev,
            at: Instant::now(),
            written: 0,
            info: Some(Info {
                name: String::new(),
                free: REFRESH_BYTES * 4,
                blocks: 1024,
            }),
            magic: Some(0xEF53),
        }));
        roomy.charge(1);
        fsinfo::test_reset_statfs();
        roomy.read(&path, dev, 5120, false);
        assert_eq!(fsinfo::statfs_calls(), 0);
    }
}
