// Deterministic tests for remote batch Undo, half-failed batch Undo, and URI-targeted Trash opens.
use super::*;
use crate::backend::hometrash;
use crate::backend::testdir::TestDir;
use crate::backend::trash::{trash_checked, STAND_IN};
use crate::backend::undo::{Journal, Step};
use std::os::unix::fs::PermissionsExt;

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        test_set_mount_body(None);
        hometrash::set_test_trash_root(None);
        STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

fn nfs_body(mount: &Path) -> String {
    format!(
        "51 22 0:92 / {} rw - nfs4 127.0.0.1:/export rw\n",
        mount.display()
    )
}

#[test]
fn remote_batch_undo_partial_failure_reports_counts_preserves_files_and_consumes_entry() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-batch-undo-partial");
    let mnt = d.dir("mnt");
    d.dir("mnt/sub");
    let files: Vec<PathBuf> = (0..10)
        .map(|i| d.file(&format!("mnt/sub/f{i:02}.txt"), &format!("orig-{i}")))
        .collect();
    let body = nfs_body(&mnt);
    test_set_mount_body(Some(body.clone()));
    let _iomount = crate::backend::iomount::test_hold_body(body);

    let (ok, failed, reason) = trash_checked(&files, None).expect("trash 10 files");
    assert_eq!((ok.len(), failed, reason.as_str()), (10, 0, ""));

    // Block one destination so batch Undo fails mid-batch.
    let blocked = &files[0];
    std::fs::write(blocked, "fresh-replacement").unwrap();

    let mut journal = Journal::new();
    let steps: Vec<Step> = ok.into_iter().map(Step::Trashed).collect();
    journal.push(crate::backend::undo::Entry {
        op: "trash".to_string(),
        steps,
    });

    let err = journal
        .undo()
        .expect_err("blocked destination stops batch undo");
    assert!(
        err.msg.contains(crate::backend::homerestore::RESTORE_TAKEN),
        "expected RESTORE_TAKEN in {:?}",
        err.msg
    );
    assert_eq!(
        std::fs::read_to_string(blocked).unwrap(),
        "fresh-replacement"
    );

    let uid = crate::backend::manifestdir::current_uid();
    let trash_files = mnt.join(format!(".Trash-{uid}/files"));
    let trash_info = mnt.join(format!(".Trash-{uid}/info"));
    assert_eq!(
        std::fs::read_to_string(trash_files.join("f00.txt")).unwrap(),
        "orig-0"
    );
    assert!(trash_info.join("f00.txt.trashinfo").is_file());

    let mut restored = 0usize;
    let mut left_in_trash = 0usize;
    for (i, path) in files.iter().enumerate() {
        let name = format!("f{i:02}.txt");
        let in_trash = trash_files.join(&name).is_file();
        let has_info = trash_info.join(format!("{name}.trashinfo")).is_file();
        if i == 0 {
            assert!(
                in_trash && has_info,
                "blocked item must remain intact in Trash"
            );
            left_in_trash += 1;
            continue;
        }
        let at_dest = path.is_file();
        assert_ne!(at_dest, in_trash, "item {i} must be in exactly one place");
        if at_dest {
            assert_eq!(std::fs::read_to_string(path).unwrap(), format!("orig-{i}"));
            assert!(!has_info, "restored item {i} must discard its .trashinfo");
            restored += 1;
        } else {
            assert_eq!(
                std::fs::read_to_string(trash_files.join(&name)).unwrap(),
                format!("orig-{i}")
            );
            assert!(has_info, "unrestored item {i} must keep its .trashinfo");
            left_in_trash += 1;
        }
    }
    assert_eq!(restored + left_in_trash, 10, "every item accounted for");
    if restored > 0 {
        let noun = if restored == 1 {
            "item was"
        } else {
            "items were"
        };
        let expected_tail =
            format!("{restored} {noun} restored, {left_in_trash} left in the Trash");
        assert!(
            err.msg.contains(&expected_tail),
            "expected {expected_tail:?} in {:?}",
            err.msg
        );
    }

    // Matches main: the claimed undo entry is spent, so a second Undo does not replay it.
    let second = journal.undo().expect_err("second undo has nothing left");
    assert_eq!(second.msg, "there is nothing to undo");
}

#[test]
fn open_for_uri_targets_only_named_trash_root_and_enforces_sticky_bit() {
    let d = TestDir::new("open-for-uri");
    let top = d.dir("mnt").canonicalize().unwrap();
    let uid = crate::backend::manifestdir::current_uid();

    let own = locations::at(&top, true).into_iter().next().unwrap();
    let own_uri = own.root.join("files/a.txt");
    let opened = locations::open_for_uri(&top, &own_uri, &|| {})
        .unwrap()
        .expect("opens own trash");
    assert_eq!(opened.root, top.join(format!(".Trash-{uid}")));

    // Rejects arbitrary paths outside .Trash/<uid>/files and .Trash-<uid>/files.
    assert!(
        locations::open_for_uri(&top, &top.join("sub/a.txt"), &|| {})
            .unwrap()
            .is_none()
    );

    // Non-sticky .Trash is refused even when the URI names it.
    let admin = d.dir("mnt/.Trash");
    std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o777)).unwrap();
    d.dir(&format!("mnt/.Trash/{uid}/files"));
    d.dir(&format!("mnt/.Trash/{uid}/info"));
    std::fs::set_permissions(
        top.join(format!(".Trash/{uid}")),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    std::fs::set_permissions(
        top.join(format!(".Trash/{uid}/files")),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    std::fs::set_permissions(
        top.join(format!(".Trash/{uid}/info")),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    let admin_uri = top.join(format!(".Trash/{uid}/files/b.txt"));
    assert!(
        locations::open_for_uri(&top, &admin_uri, &|| {})
            .unwrap()
            .is_none(),
        "non-sticky .Trash refused"
    );

    std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o1777)).unwrap();
    let opened_admin = locations::open_for_uri(&top, &admin_uri, &|| {})
        .unwrap()
        .expect("sticky .Trash opened");
    assert_eq!(opened_admin.root, top.join(format!(".Trash/{uid}")));
}

#[test]
fn a_server_error_opening_files_or_info_is_named_by_one_undo_and_by_a_batch() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-undo-transport");
    let mnt = d.dir("mnt").canonicalize().unwrap();
    let files: Vec<PathBuf> = (0..3)
        .map(|i| d.file(&format!("mnt/f{i}.txt"), "kept"))
        .collect();
    test_set_mount_body(Some(nfs_body(&mnt)));
    let (ok, failed, _) = trash_checked(&files, None).unwrap();
    assert_eq!((ok.len(), failed), (3, 0));
    let uid = crate::backend::manifestdir::current_uid();
    let trash = mnt.join(format!(".Trash-{uid}"));
    let steps: Vec<Step> = ok.iter().cloned().map(Step::Trashed).collect();
    let undo = || {
        let one = restore_from_topdir(&ok[0]).unwrap().unwrap_err();
        let batch = try_restore_remote_batch(&steps).unwrap().unwrap_err();
        (one, batch.msg)
    };
    const ETIMEDOUT: i32 = 110;
    const ESTALE: i32 = 116;
    const EACCES: i32 = 13;
    let verify = "the Trash entry could not be verified";
    for folder in ["files", "info"] {
        let at = trash.join(folder);
        for code in [ETIMEDOUT, ESTALE] {
            locations::test_fail_at(&at, Some(code));
            let want = sshfs::transport_message(&std::io::Error::from_raw_os_error(code), false);
            assert_ne!(want, verify);
            assert_eq!(undo(), (want.clone(), want), "{folder} {code}");
        }
        locations::test_fail_at(&at, Some(EACCES));
        assert_eq!(undo(), (verify.into(), verify.into()), "{folder}");
        locations::test_fail_at(&at, None);
        assert_eq!(std::fs::read_dir(&at).unwrap().count(), 3, "nothing moved");
    }
    try_restore_remote_batch(&steps)
        .unwrap()
        .expect("the server is back");
    assert!(files.iter().all(|file| file.is_file()));
}

#[test]
fn a_folder_the_server_gives_to_someone_else_is_removed_again() {
    let d = TestDir::new("nfs-squash");
    let (top, dev) = locations::open_dir_nofollow(&d.dir("mnt")).unwrap();
    let name = OsStr::new(".Trash-x");
    // Another device number fails the same check as another owner does.
    assert!(locations::child(&top, dev + 1, name, true, &|| {}).is_none());
    assert!(
        !d.join("mnt/.Trash-x").exists(),
        "the new folder went again"
    );
    d.dir("mnt/.Trash-x");
    assert!(locations::child(&top, dev + 1, name, true, &|| {}).is_none());
    assert!(
        d.join("mnt/.Trash-x").is_dir(),
        "a folder found there stays"
    );
}

#[test]
fn undo_puts_an_item_back_into_a_folder_that_cannot_be_read() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-undo-drop-folder");
    let mnt = d.dir("mnt");
    let drop_folder = d.dir("mnt/drop");
    let files: Vec<PathBuf> = (0..3)
        .map(|i| d.file(&format!("mnt/drop/f{i}.txt"), "kept"))
        .collect();
    test_set_mount_body(Some(nfs_body(&mnt)));
    let (ok, failed, _) = trash_checked(&files, None).unwrap();
    assert_eq!((ok.len(), failed), (3, 0));
    let steps: Vec<Step> = ok[1..].iter().cloned().map(Step::Trashed).collect();
    std::fs::set_permissions(&drop_folder, std::fs::Permissions::from_mode(0o300)).unwrap();
    let one = restore_from_topdir(&ok[0]);
    let batch = try_restore_remote_batch(&steps);
    std::fs::set_permissions(&drop_folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(one, Some(Ok(())));
    batch.unwrap().expect("a batch needs no read permission");
    assert!(files.iter().all(|file| file.is_file()));
}

#[test]
fn undo_of_a_home_folder_on_nfs_goes_through_the_home_restore() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-home-undo");
    let mnt = d.dir("mnt");
    let home = d.dir("mnt/user/.local/share/Trash");
    let files: Vec<PathBuf> = (0..3)
        .map(|i| d.file(&format!("mnt/user/f{i}.txt"), &format!("home-{i}")))
        .collect();
    hometrash::set_test_trash_root(Some(home.clone()));
    let body = nfs_body(&mnt);
    test_set_mount_body(Some(body.clone()));
    let _iomount = crate::backend::iomount::test_hold_body(body);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(std::rc::Rc::new(|args: &[&str]| {
            panic!("gio was asked for {args:?}")
        }));
    });
    let (ok, failed, reason) = trash_checked(&files, None).unwrap();
    assert_eq!((ok.len(), failed, reason.as_str()), (3, 0, ""));
    assert!(files.iter().all(|file| !file.exists()));

    let steps: Vec<Step> = ok.into_iter().map(Step::Trashed).collect();
    assert!(
        try_restore_remote_batch(&steps).is_none(),
        "a home Trash entry is not a remote one"
    );
    let mut journal = Journal::new();
    journal.push(crate::backend::undo::Entry {
        op: "trash".to_string(),
        steps,
    });
    journal.undo().expect("the home restore takes them back");
    for (i, file) in files.iter().enumerate() {
        assert_eq!(std::fs::read_to_string(file).unwrap(), format!("home-{i}"));
    }
    for folder in ["files", "info"] {
        let left = std::fs::read_dir(home.join(folder)).unwrap().count();
        assert_eq!(left, 0, "{folder}");
    }
    let uid = crate::backend::manifestdir::current_uid();
    assert!(!mnt.join(format!(".Trash-{uid}")).exists());
}
