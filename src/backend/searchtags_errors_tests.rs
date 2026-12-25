use super::{names_list, remote_body, wait_workers_drain, WORKER_SLOT_TEST_LOCK};
use crate::backend::searchtags::bound::{Bound, ReadFn};
use crate::backend::testdir::TestDir;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn mount_body(mount: &Path, fstype: &str, src: &str) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - {fstype} {src} rw\n",
        mount.display()
    )
}

#[test]
fn overlayfs_per_file_enotsup_never_hides_later_tagged_files() {
    let d = TestDir::new("tagoverlayenotsup");
    let bound = Bound::new(d.path(), &mount_body(d.path(), "overlay", "overlay"));
    let rels: Vec<Vec<u8>> = ["a.txt", "b.txt", "c.txt", "d.txt"]
        .into_iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let refusing = d.join("b.txt");
    let reader: ReadFn = Arc::new(move |path| {
        if path == refusing {
            Err(crate::backend::tags::ENOTSUP)
        } else {
            Ok(vec!["Red".to_string()])
        }
    });
    let first = bound.read_with(&rels, &stop, Arc::clone(&reader), Duration::from_secs(2));
    assert_eq!(first[0].as_deref(), Some(&["Red".to_string()][..]));
    assert_eq!(first[1].as_deref(), Some(&[][..]));
    assert_eq!(first[2].as_deref(), Some(&["Red".to_string()][..]), "c.txt after ENOTSUP must keep Red");
    assert_eq!(first[3].as_deref(), Some(&["Red".to_string()][..]), "d.txt after ENOTSUP must keep Red");

    // A later reread on the same Bound (for example after tagging a file) must still read real tags.
    let reread = bound.read_with(&[b"c.txt".to_vec()], &stop, reader, Duration::from_secs(2));
    assert_eq!(reread[0].as_deref(), Some(&["Red".to_string()][..]));
}

#[test]
fn btrfs_subvolume_placeholder_enotsup_never_hides_later_tagged_files() {
    let d = TestDir::new("tagbtrfssubvol");
    let bound = Bound::new(d.path(), &mount_body(d.path(), "btrfs", "/dev/sda2"));
    let rels: Vec<Vec<u8>> = ["nested_subvol", "a.txt", "other_subvol", "b.txt"]
        .into_iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let s1 = d.join("nested_subvol");
    let s2 = d.join("other_subvol");
    let reader: ReadFn = Arc::new(move |path| {
        if path == s1 || path == s2 {
            Err(crate::backend::tags::ENOTSUP)
        } else {
            Ok(vec!["Blue".to_string()])
        }
    });
    let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
    assert_eq!(have[0].as_deref(), Some(&[][..]));
    assert_eq!(have[1].as_deref(), Some(&["Blue".to_string()][..]), "tagged file after leading ENOTSUP must be found");
    assert_eq!(have[2].as_deref(), Some(&[][..]));
    assert_eq!(have[3].as_deref(), Some(&["Blue".to_string()][..]), "tagged file after middle ENOTSUP must be found");
}

#[test]
fn mergerfs_and_nfs4_per_file_enotsup_never_hides_later_tagged_files() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    for (fstype, src) in [("fuse.mergerfs", "pool"), ("nfs4", "server:/export"), ("cifs", "//srv/share")] {
        let d = TestDir::new("tagpoolenotsup");
        let bound = Bound::new(d.path(), &mount_body(d.path(), fstype, src));
        let rels: Vec<Vec<u8>> = ["a.txt", "fat_branch.txt", "c.txt", "d.txt"]
            .into_iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let refusing = d.join("fat_branch.txt");
        let reader: ReadFn = Arc::new(move |path| {
            if path == refusing {
                Err(crate::backend::tags::ENOTSUP)
            } else {
                Ok(vec!["Green".to_string()])
            }
        });
        let have = bound.read_with(&rels, &stop, Arc::clone(&reader), Duration::from_secs(2));
        assert_eq!(have[0].as_deref(), Some(&["Green".to_string()][..]), "{fstype}: a.txt");
        assert_eq!(have[1].as_deref(), Some(&[][..]), "{fstype}: refusing file stays untagged");
        assert_eq!(have[2].as_deref(), Some(&["Green".to_string()][..]), "{fstype}: c.txt after ENOTSUP");
        assert_eq!(have[3].as_deref(), Some(&["Green".to_string()][..]), "{fstype}: d.txt after ENOTSUP");
        // Also when the refusing file is first (probe row).
        let first_refusing: Vec<Vec<u8>> = ["fat_branch.txt", "a.txt", "c.txt"]
            .into_iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let second = bound.read_with(&first_refusing, &stop, reader, Duration::from_secs(2));
        assert_eq!(second[0].as_deref(), Some(&[][..]), "{fstype}: leading refusing file");
        assert_eq!(second[1].as_deref(), Some(&["Green".to_string()][..]), "{fstype}: a.txt after leading ENOTSUP");
        assert_eq!(second[2].as_deref(), Some(&["Green".to_string()][..]), "{fstype}: c.txt after leading ENOTSUP");
    }
    wait_workers_drain(0);
}

#[test]
fn uniform_remote_mounts_still_short_circuit_on_enotsup() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    for (fstype, src) in [("fuse.sshfs", "host:/share"), ("fuse.rclone", "remote:")] {
        let d = TestDir::new("taguniformenotsup");
        let bound = Bound::new(d.path(), &mount_body(d.path(), fstype, src));
        let rels = names_list(40);
        let stop = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let reader: ReadFn = Arc::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Err(crate::backend::tags::ENOTSUP)
        });
        let first = bound.read_with(&rels, &stop, Arc::clone(&reader), Duration::from_secs(2));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{fstype} must short-circuit after 1 ENOTSUP");
        assert!(first.iter().all(|slot| slot.as_deref() == Some(&[][..])));
        let second = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{fstype} second batch must ask 0 times");
        assert!(second.iter().all(|slot| slot.as_deref() == Some(&[][..])));
    }
    wait_workers_drain(0);
}

#[test]
fn remote_transport_errors_leave_rows_unread_instead_of_complete() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    for (name, code) in [
        ("ENOTCONN", libc::ENOTCONN),
        ("EIO", libc::EIO),
        ("ETIMEDOUT", libc::ETIMEDOUT),
        ("ESTALE", libc::ESTALE),
        ("EHOSTDOWN", libc::EHOSTDOWN),
        ("EHOSTUNREACH", libc::EHOSTUNREACH),
    ] {
        let d = TestDir::new("tagtransporterr");
        let bound = Bound::new(d.path(), &remote_body(d.path()));
        let rels = names_list(40);
        let stop = Arc::new(AtomicBool::new(false));
        let reader: ReadFn = Arc::new(move |_| Err(code));
        let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
        let unread = have.iter().filter(|slot| slot.is_none()).count();
        assert_eq!(unread, 40, "{name}: all 40 rows must stay unread (None), got {unread}");
    }

    // Per-file non-transport errors stay complete (untagged, not partial).
    for (name, code) in [("ENOENT", libc::ENOENT), ("EACCES", libc::EACCES), ("EPERM", libc::EPERM)] {
        let d = TestDir::new("tagnontransport");
        let bound = Bound::new(d.path(), &remote_body(d.path()));
        let rels = names_list(8);
        let stop = Arc::new(AtomicBool::new(false));
        let reader: ReadFn = Arc::new(move |_| Err(code));
        let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
        assert!(
            have.iter().all(|slot| slot.as_deref() == Some(&[][..])),
            "{name}: non-transport errors must settle empty and complete"
        );
    }
    wait_workers_drain(0);
}

#[test]
fn single_estale_or_eio_leaves_failing_row_unread_and_keeps_sibling_tags() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    for code in [libc::ESTALE, libc::EIO] {
        let d = TestDir::new("tagsingleerr");
        let bound = Bound::new(d.path(), &mount_body(d.path(), "nfs4", "srv:/share"));
        let rels = names_list(10);
        let stop = Arc::new(AtomicBool::new(false));
        let bad = d.join("f000.txt");
        let reader: ReadFn = Arc::new(move |path| {
            if path == bad {
                Err(code)
            } else {
                Ok(vec!["Purple".to_string()])
            }
        });
        let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
        assert!(have[0].is_none(), "failing row (errno {code}) must stay unread for partial reporting");
        assert!(
            have[1..].iter().all(|slot| slot.as_deref() == Some(&["Purple".to_string()][..])),
            "healthy sibling rows must still return their tags (errno {code})"
        );
    }
    wait_workers_drain(0);
}

#[test]
fn local_eio_leaves_failing_row_unread_while_reading_siblings() {
    let d = TestDir::new("taglocaleio");
    let bound = Bound::new(d.path(), &mount_body(d.path(), "ext4", "/dev/sda1"));
    let rels: Vec<Vec<u8>> = ["a.txt", "bad.txt", "c.txt"]
        .into_iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let bad = d.join("bad.txt");
    let reader: ReadFn = Arc::new(move |path| {
        if path == bad {
            Err(libc::EIO)
        } else {
            Ok(vec!["Orange".to_string()])
        }
    });
    let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
    assert_eq!(have[0].as_deref(), Some(&["Orange".to_string()][..]));
    assert!(have[1].is_none(), "local EIO must leave row unread");
    assert_eq!(have[2].as_deref(), Some(&["Orange".to_string()][..]));
}

#[test]
fn transport_error_in_tag_pass_surfaces_partial_unreadable_status() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    for (name, code) in [
        ("ENOTCONN", libc::ENOTCONN),
        ("EIO", libc::EIO),
        ("ETIMEDOUT", libc::ETIMEDOUT),
        ("ESTALE", libc::ESTALE),
    ] {
        let d = TestDir::new("tagpasspartial");
        d.file("a.txt", "");
        d.file("b.txt", "");
        let mut index = crate::backend::searchindex::Index::new();
        index.push("a.txt", false);
        index.push("b.txt", false);
        let index = Arc::new(std::sync::Mutex::new(index));
        let reader: ReadFn = Arc::new(move |_| Err(code));
        let bound = Bound::new(d.path(), &remote_body(d.path())).with_reader(reader);
        let pass = crate::backend::searchtags::Pass::new(2, bound);
        let (tx, _rx) = crate::backend::events::channel();
        crate::backend::searchtags::read_all(&pass, &index, 2, &tx);
        assert!(
            pass.unread_failed.load(Ordering::Relaxed),
            "{name}: transport error must raise unread_failed so search reports partial unreadable"
        );
        let mut tags = crate::backend::searchtags::Tags::new(tx);
        tags.install_pass_for_test(pass);
        let terms = crate::backend::searchtags::Tags::terms("tag:Red");
        let reason = tags.partial_reason(&terms);
        assert_eq!(reason, Some("unreadable"), "{name}: partial_reason must be unreadable");
        let wire = crate::backend::searchreq::searched_status_line(0, 2, 1.0, 1, false, reason);
        assert!(wire.contains(r#""partial":true,"partial_reason":"unreadable""#), "{name}: wire {wire}");
    }
    wait_workers_drain(0);
}
