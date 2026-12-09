//! Inotify does not report mapped writes, so reuse also checks the requested inode's facts.
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

pub(super) fn read(path: &Path) -> Option<Stamp> {
    #[cfg(test)]
    {
        super::super::meta::SEARCH_STAT_CALLS.with(|calls| calls.set(calls.get() + 1));
        super::Cache::test_record_stat_path(path);
    }
    let meta = super::super::statx::entry(path)?;
    Some(Stamp {
        device: meta.dev,
        inode: meta.ino,
        size: meta.size,
        mode: meta.mode,
        modified: meta.mtime,
        changed: meta.ctime,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn gh486_a_search_row_stamp_stats_without_automount() {
        let d = crate::backend::testdir::TestDir::new("stamp-automount");
        std::fs::create_dir(d.join("autodir")).unwrap();
        let w = crate::backend::statx::calls::watch(d.path());
        assert!(super::read(&d.join("autodir")).is_some());
        assert_eq!(
            w.flags_for("autodir"),
            [libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT]
        );
    }
}
