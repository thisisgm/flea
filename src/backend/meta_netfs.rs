//! NFS sort pass: read the directory again with READDIRPLUS, so the kernel holds every row's figures before the rows are asked.
use super::remote::SLOW_ROW_MS;
use super::statx;
use crate::backend::dirsize::{for_each_held, Stop};
use crate::backend::iomount;
use crate::oflags::O_DIRECTORY;
use std::ffi::CStr;
use std::fs::File;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Instant;

// Matches glibc opendir buffer so Linux NFS keeps READDIRPLUS active across large directories.
const WARM_DENTS_BYTES: usize = 32 * 1024;
// Three consecutive slow stats indicate missing READDIRPLUS (e.g. nordirplus), not scheduler jitter.
const SLOW_STREAK_LIMIT: usize = 3;

// Held figures answer in microseconds; a row this slow was asked of the server, however near it is.
const ASKED_ROW_MS: f64 = 0.2;
// Half of this many rows asked of the server one by one lose to the parallel pass; a few are only a busy processor.
const ROWS_PER_CHECK: usize = 64;

// Only NFS answers a directory read with every row's attributes this way; nordirplus turns that off.
pub(super) fn reads_plus(base: &Path) -> bool {
    let Ok(table) = iomount::mount_table() else {
        return false;
    };
    table.enclosing_raw(&table.resolve_path(base)).is_some_and(|entry| {
        matches!(entry.fstype(), "nfs" | "nfs4") && !entry.super_options().split(',').any(|opt| opt == "nordirplus")
    })
}

// Drops cached plain-READDIR pages and reads the folder while interleaving DONT_SYNC statx so Linux keeps READDIRPLUS on.
// Returns the open directory handle on success so stat_all avoids a second open(dir) close-to-open GETATTR RTT.
pub(super) fn warm_readdirplus(base: &Path, pace: Option<&iomount::Pace>) -> Option<File> {
    warm_readdirplus_with(base, pace, |fd, name| {
        let t0 = Instant::now();
        let _ = statx::statx_at_dont_sync(fd, name, statx::STATX_SORT);
        t0.elapsed().as_secs_f64() * 1000.0
    })
}

fn warm_readdirplus_with(
    base: &Path,
    pace: Option<&iomount::Pace>,
    mut probe: impl FnMut(RawFd, &CStr) -> f64,
) -> Option<File> {
    let stopped = || pace.is_some_and(iomount::Pace::stopped);
    let beat = || {
        if let Some(active) = pace {
            active.beat();
        }
    };
    if stopped() {
        return None;
    }
    let dir = File::options()
        .read(true)
        .custom_flags(O_DIRECTORY)
        .open(base)
        .ok()?;
    beat();
    // The listing left this folder's names cached without figures, and Linux would read those again.
    flea::prefetch::drop_cached(&dir);
    let fd = dir.as_raw_fd();
    let mut buf = vec![0u8; WARM_DENTS_BYTES];
    let (mut seen, mut asked, mut slow_streak) = (0usize, 0usize, 0usize);
    let whole = for_each_held(&dir, &mut buf, Stop::Local(&stopped), |name| {
        if seen.is_multiple_of(ROWS_PER_CHECK) {
            beat();
            asked = 0;
        }
        seen += 1;
        let ms = probe(fd, name);
        slow_streak = if ms >= SLOW_ROW_MS { slow_streak + 1 } else { 0 };
        asked += usize::from(ms >= ASKED_ROW_MS);
        slow_streak < SLOW_STREAK_LIMIT && asked <= ROWS_PER_CHECK / 2
    });
    beat();
    whole.then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::listing::Listing;
    use crate::backend::meta::stat_all;
    use crate::backend::statx::calls::watch;
    use crate::backend::testdir::TestDir;

    fn listing_of(names: &[&str]) -> Listing {
        let mut l = Listing::new();
        for name in names {
            l.push(name, false);
        }
        l
    }

    #[test]
    fn an_nfs_sort_reads_held_figures_and_every_other_mount_asks_again() {
        let dir = TestDir::new("netfs-sort-flags");
        dir.file("a.txt", "aaa");
        dir.file("b.txt", "b");
        let l = listing_of(&["a.txt", "b.txt"]);
        let sync_flags = statx::AT_SYMLINK_NOFOLLOW | statx::AT_NO_AUTOMOUNT;
        let dont_sync_flags = sync_flags | statx::AT_STATX_DONT_SYNC;

        for (kind, opts, expect_dont_sync) in [
            ("nfs4", "rw,vers=4.1", true),
            ("nfs", "rw,vers=3", true),
            ("cifs", "rw,vers=3.1.1", false),
            ("nfs4", "rw,vers=4.1,nordirplus", false),
            ("fuse.sshfs", "rw", false),
            ("ext4", "rw", false),
        ] {
            let body = format!(
                "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:9 / {} rw - {kind} srv:/x {opts}\n",
                dir.path().display()
            );
            let _held = iomount::test_hold_body(body);
            let w = watch(dir.path());
            let (stats, _) = stat_all(dir.path(), &l);
            assert_eq!((stats[0].size, stats[1].size), (3, 1), "{kind} {opts}");
            let expected = if expect_dont_sync {
                dont_sync_flags
            } else {
                sync_flags
            };
            for name in ["a.txt", "b.txt"] {
                let flags = w.flags_for(name);
                assert!(!flags.is_empty(), "{kind} {opts} {name}");
                assert!(
                    flags.iter().all(|&f| f == expected),
                    "{kind} {opts} {name}: got {flags:?}, expected {expected:#x}"
                );
            }
        }
    }

    #[test]
    fn warm_readdirplus_bails_on_consecutive_slow_stats_and_honors_stopped_pace() {
        let dir = TestDir::new("netfs-warm-bail");
        let sub = dir.dir("sub");
        for i in 0..10 {
            std::fs::write(sub.join(format!("f{i:02}")), "x").unwrap();
        }
        // Consecutive slow stats (unadvertised nordirplus) stop after SLOW_STREAK_LIMIT probes.
        let mut probed = 0usize;
        assert!(warm_readdirplus_with(&sub, None, |_, _| {
            probed += 1;
            SLOW_ROW_MS + 1.0
        })
        .is_none());
        assert_eq!(probed, SLOW_STREAK_LIMIT);

        // Isolated slow hits (e.g. scheduler preemption) do not abort the warm pass.
        let mut seen = 0usize;
        assert!(warm_readdirplus_with(&sub, None, |_, _| {
            seen += 1;
            if seen.is_multiple_of(3) {
                SLOW_ROW_MS + 1.0
            } else {
                0.01
            }
        })
        .is_some());
        assert_eq!(seen, 10);

        // A near server without READDIRPLUS never reaches SLOW_ROW_MS, so the share of asked rows ends the pass.
        let many = dir.dir("many");
        for i in 0..ROWS_PER_CHECK * 3 {
            std::fs::write(many.join(format!("f{i:03}")), "x").unwrap();
        }
        let mut near = 0usize;
        assert!(warm_readdirplus_with(&many, None, |_, _| {
            near += 1;
            1.0
        })
        .is_none());
        assert_eq!(near, ROWS_PER_CHECK / 2 + 1);

        // Every other row slowed by a busy processor is not that, however long the folder is.
        let mut busy = 0usize;
        assert!(warm_readdirplus_with(&many, None, |_, _| {
            busy += 1;
            if busy.is_multiple_of(2) { 1.0 } else { 0.01 }
        })
        .is_some());
        assert_eq!(busy, ROWS_PER_CHECK * 3);

        // A stopped Pace aborts before probing any entry.
        let pace = iomount::Pace::test_stoppable();
        pace.stop_for_test();
        let mut after_stop = 0usize;
        assert!(warm_readdirplus_with(&sub, Some(&pace), |_, _| {
            after_stop += 1;
            0.01
        })
        .is_none());
        assert_eq!(after_stop, 0);
    }
}
