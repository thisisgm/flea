use super::reader::{answer_path, servers, TEST_NOTICES};
use super::tests::{asked, returned, with_server};
use super::*;
use crate::backend::events::{channel, Event};
use crate::backend::iomount::{test_hold_body, CALL_DEADLINE};
use crate::backend::listing::GioMeta;
use crate::backend::meta::{stat_range, Meta};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

fn notices() -> Receiver<Event> {
    let (tx, rx) = channel();
    TEST_NOTICES.with_borrow_mut(|slot| *slot = Some(tx));
    rx
}

#[test]
fn steadily_answering_rows_recover_after_more_than_five_seconds() {
    let d = TestDir::new("rows-progress");
    let mount = d.dir("share");
    let received = notices();
    let calls = Arc::new(AtomicUsize::new(0));
    let jobs = || (0..81).map(|row| (mount.clone(), row, 0)).collect();
    let began = Instant::now();
    let recovery = Arc::default();
    let row_path = |row: &usize| d.join(&row.to_string());
    let initial = read(
        d.path(),
        Some(&recovery),
        false,
        jobs(),
        {
            let calls = Arc::clone(&calls);
            move |_, row: &usize, _| {
                let delay = if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                    650
                } else {
                    515
                };
                std::thread::sleep(Duration::from_millis(delay));
                row + 1
            }
        },
        row_path,
    );
    assert_eq!(initial, vec![None; 81]);
    returned(&mount);
    assert!(began.elapsed() > CALL_DEADLINE);
    assert!(
        matches!(received.try_recv(), Ok(Event::RowsRecovered(notice)) if notice.claim(Some(&recovery)))
    );
    assert!(!servers()[&mount].silent);
    assert!(calls.load(Ordering::Relaxed) >= 82);
    let next = read(
        d.path(),
        Some(&recovery),
        false,
        jobs(),
        |_, row, _| {
            std::thread::sleep(Duration::from_millis(120));
            row + 1
        },
        row_path,
    );
    assert!(next
        .iter()
        .enumerate()
        .all(|(row, value)| *value == Some(row + 1)));
}

#[test]
fn slow_directory_links_on_two_servers_recover_their_folder_kinds() {
    let d = TestDir::new("rows-two-servers");
    let mounts = [d.dir("a"), d.dir("b")];
    let mut listing = Listing::new();
    for (name, target) in [
        ("first", &mounts[0]),
        ("second", &mounts[0]),
        ("third", &mounts[1]),
    ] {
        symlink(target, d.join(name)).unwrap();
        listing.push_entry(name, false, true);
    }
    let body = format!(
        "{}31 1 0:46 / {} rw - nfs4 h:/ rw\n",
        with_server(&mounts[0]),
        mounts[1].display()
    );
    let _table = test_hold_body(body);
    let received = notices();
    listing.base_ino = Some(1);
    fn slow_link(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Meta {
        let ms = match name {
            "first" => 1400,
            "second" => 4100,
            _ => 900,
        };
        std::thread::sleep(Duration::from_millis(ms));
        super::super::meta_one(dir, name, buf)
    }
    let initial = pass(d.path(), &listing, 0..3, slow_link, |dir| {
        let mut buf = [0; super::super::NAME_BUF_BYTES];
        (
            (0..3)
                .map(|i| super::super::meta_one(&dir, listing.name(i), &mut buf))
                .collect(),
            0.0,
        )
    })
    .0;
    assert!(initial.iter().all(|row| !row.target_is_dir));
    for mount in &mounts {
        returned(mount);
        assert!(!servers()[mount].silent);
    }
    for _ in &mounts {
        assert!(
            matches!(received.try_recv(), Ok(Event::RowsRecovered(notice)) if notice.claim(again(&listing)))
        );
    }
    assert!(stat_range(d.path(), &listing, 0, 3)
        .0
        .iter()
        .all(|row| row.target_is_dir));
}

#[test]
fn a_failing_idle_trigger_is_not_proof_the_mount_answered() {
    let d = TestDir::new("rows-idle-trigger");
    let mount = d.dir("auto");
    let idle = with_server(&mount).replace("fuse.sshfs", "autofs");
    let _table = test_hold_body(idle.clone());
    let received = notices();
    assert!(
        super::super::statx::answers(&mount),
        "the trigger inode exists"
    );
    let recovery = Arc::default();
    assert_eq!(
        read(
            d.path(),
            Some(&recovery),
            false,
            vec![(mount.clone(), (), 0)],
            |_, _, _| {
                std::thread::sleep(FIRST_WAIT + Duration::from_millis(70));
                1
            },
            |()| d.join("row"),
        ),
        [None]
    );
    returned(&mount);
    assert!(servers()[&mount].silent && received.try_recv().is_err());
    let actual = d.dir("auto/live");
    let table = MountTable::parse(&format!(
        "{idle}31 30 0:46 / {} rw - nfs4 h:/ rw\n",
        actual.display()
    ));
    assert_eq!(answer_path(&mount, &table), Some(actual.as_path()));
    let table = MountTable::parse(&format!(
        "{idle}31 30 0:46 / {} rw - nfs4 h:/ rw\n",
        mount.display()
    ));
    assert_eq!(answer_path(&mount, &table), Some(mount.as_path()));
}

#[test]
fn an_efi_disk_hides_its_automount_and_skips_link_classification() {
    let d = TestDir::new("rows-efi-overlay");
    d.file("local", "disk");
    symlink("local", d.join("link")).unwrap();
    let mut listing = Listing::new();
    listing.push_entry("link", false, true);
    let body = format!(
        "{}31 30 8:2 / /efi rw - vfat /dev/b rw\n",
        with_server(Path::new("/efi")).replace("fuse.sshfs", "autofs")
    );
    let _table = test_hold_body(body);
    assert!(network(&iomount::mount_table().unwrap()).next().is_none());
    assert!(
        Reach::of(d.path(), &listing, 0..1).is_none(),
        "no extra readlink pass"
    );
    assert_ne!(stat_range(d.path(), &listing, 0, 1).0[0].mode, 0);
}

#[test]
fn gvfs_cached_rows_do_not_skip_a_neighboring_server() {
    let d = TestDir::new("rows-mixed");
    let share = d.dir("share");
    d.file("share/remote", "remote");
    let mut listing = Listing::new();
    listing.push("cached", false);
    listing.push("share/remote", false);
    listing.gio_meta.push(GioMeta {
        name_off: 0,
        mode: 0o100644,
        size: 123,
        mtime: 456,
    });
    let _table = test_hold_body(with_server(&share));
    let rows = stat_range(d.path(), &listing, 0, 2).0;
    assert!(
        asked(&share),
        "the uncached row must use the bounded reader"
    );
    assert_eq!((rows[0].size, rows[0].mtime, rows[1].size), (123, 456, 6));
}

#[test]
fn a_single_file_bind_is_bounded_in_a_regular_file_window() {
    let d = TestDir::new("rows-file-bind");
    d.file("bound", "remote");
    d.file("local", "local");
    let mount = d.join("bound");
    let body = with_server(&mount).replace("0:45 / ", "0:45 /file ");
    let _table = test_hold_body(body);
    let mut listing = Listing::new();
    listing.push("bound", false);
    listing.push("local", false);
    fn delayed(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Meta {
        std::thread::sleep(FIRST_WAIT * 2);
        super::super::meta_one(dir, name, buf)
    }
    let start = Instant::now();
    let rows = pass(d.path(), &listing, 0..1, delayed, |dir| {
        let mut buf = [0; super::super::NAME_BUF_BYTES];
        (vec![super::super::meta_one(&dir, "bound", &mut buf)], 0.0)
    })
    .0;
    assert!(asked(&mount));
    assert_eq!(rows[0].mode, 0);
    assert!(start.elapsed() < FIRST_WAIT * 2);
    returned(&mount);
    assert_eq!(stat_range(d.path(), &listing, 0, 2).0[0].size, 6);
}

#[test]
fn recovery_of_a_file_link_with_identical_facts_emits_no_change() {
    let d = TestDir::new("rows-same-link");
    let share = d.dir("share");
    d.file("share/file", "body");
    symlink(d.join("share/file"), d.join("to-file")).unwrap();
    let mut listing = Listing::new();
    listing.base_ino = Some(1);
    listing.push_entry("to-file", false, true);
    let _table = test_hold_body(with_server(&share));
    let received = notices();
    fn delayed(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Meta {
        std::thread::sleep(Duration::from_millis(700));
        super::super::meta_one(dir, name, buf)
    }
    let initial = pass(d.path(), &listing, 0..1, delayed, |dir| {
        let mut buf = [0; super::super::NAME_BUF_BYTES];
        (vec![super::super::meta_one(&dir, "to-file", &mut buf)], 0.0)
    })
    .0;
    returned(&share);
    assert!(!servers()[&share].silent);
    assert!(
        received.try_recv().is_err(),
        "equal row facts must not trigger a refresh"
    );
    let next = stat_range(d.path(), &listing, 0, 1).0;
    assert!(initial == next && !next[0].target_is_dir);
}

#[test]
fn a_row_that_goes_silent_for_five_seconds_never_refreshes() {
    let d = TestDir::new("rows-long-stall");
    let mount = d.dir("share");
    let received = notices();
    let jobs = vec![(mount.clone(), (), 0)];
    let recovery = Arc::default();
    let rows = read(
        d.path(),
        Some(&recovery),
        false,
        jobs,
        |_, _, _| {
            std::thread::sleep(CALL_DEADLINE + Duration::from_millis(100));
            1
        },
        |()| d.join("row"),
    );
    assert_eq!(rows, [None]);
    returned(&mount);
    assert!(servers()[&mount].silent && received.try_recv().is_err());
}
