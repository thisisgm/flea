// Deterministic regression tests for kernel NFS (nfs, nfs4) topdir Trash.
use super::*;
use crate::backend::hometrash;
use crate::backend::mountinfo::{self, TopdirKind};
use crate::backend::testdir::TestDir;
use crate::backend::trash::{
    restore, test_list_calls, test_reset_list_calls, trash_checked, STAND_IN,
};
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::rc::Rc;

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        test_set_mount_body(None);
        test_set_mount_options(Some(Default::default()));
        hometrash::set_test_trash_root(None);
        STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

fn ok_output() -> std::process::Output {
    std::process::Output {
        status: std::process::ExitStatus::from_raw(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

fn nfs_body(fstype: &str, mount: &Path, root: &str, opts: &str) -> String {
    format!(
        "51 22 0:92 {root} {} {opts} - {fstype} 127.0.0.1:/export {opts}\n",
        mount.display()
    )
}

// Deterministic proof: 20 files on an nfs4 mount trash and restore with 0 gio processes and 0 per-file mount link probes.
#[test]
fn nfs4_twenty_files_trash_and_restore_without_gio_or_mount_probes() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs4-twenty-proof");
    let mnt = d.dir("mnt");
    d.dir("mnt/sub");
    let files: Vec<PathBuf> = (0..20)
        .map(|i| d.file(&format!("mnt/sub/f{i:02}.txt"), &format!("payload-{i}")))
        .collect();
    let body = nfs_body("nfs4", &mnt, "/", "rw");
    test_set_mount_body(Some(body.clone()));
    let _iomount = crate::backend::iomount::test_hold_body(body);

    let gio_calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = Rc::clone(&gio_calls);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            seen.borrow_mut().push(args.join(" "));
            if args.first() == Some(&"trash") && !args.contains(&"--list") {
                for p in &args[2..] {
                    let _ = std::fs::remove_file(p);
                }
            }
            Some(ok_output())
        }));
    });
    test_reset_list_calls();
    mountinfo::test_reset_link_reads();

    let (ok, failed, reason) = trash_checked(&files, None).expect("nfs4 trash succeeds");
    assert_eq!((ok.len(), failed, reason.as_str()), (20, 0, ""));
    assert_eq!(
        gio_calls.borrow().len(),
        0,
        "expected 0 gio spawns, got {:?}",
        gio_calls.borrow()
    );
    assert_eq!(test_list_calls(), 0, "expected 0 gio trash --list calls");
    assert_eq!(
        mountinfo::test_link_reads().len(),
        0,
        "expected 0 per-file mount link probes"
    );
    assert!(
        list().is_empty() && roots().is_empty(),
        "passive discovery never opens nfs4 mounts"
    );

    let uid = crate::backend::manifestdir::current_uid();
    let trash_dir = mnt.join(format!(".Trash-{uid}"));
    for (i, entry) in ok.iter().enumerate() {
        let name = format!("f{i:02}.txt");
        let stored = resolve(&entry.uri).unwrap().path;
        assert_eq!(
            std::fs::read_to_string(&stored).unwrap(),
            format!("payload-{i}")
        );
        let info =
            std::fs::read_to_string(trash_dir.join("info").join(info_name(stored.file_name().unwrap())))
                .unwrap();
        assert!(
            info.starts_with(&format!("[Trash Info]\nPath=sub/{name}\nDeletionDate=")),
            "unexpected trashinfo: {info}"
        );
    }

    for entry in &ok {
        restore(entry).expect("nfs4 restore succeeds");
    }
    assert_eq!(
        gio_calls.borrow().len(),
        0,
        "expected 0 gio spawns during restore"
    );
    for (i, file) in files.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            format!("payload-{i}")
        );
    }
    assert_eq!(
        std::fs::read_dir(trash_dir.join("files")).unwrap().count(),
        0
    );
    assert_eq!(
        std::fs::read_dir(trash_dir.join("info")).unwrap().count(),
        0
    );
}

#[test]
fn nfs_classification_and_admin_sticky_trash_rules() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-classify");
    let mnt = d.dir("mnt");
    let file = d.file("mnt/a.txt", "alpha");

    for fstype in ["nfs", "nfs4"] {
        let parsed = mountinfo::topdir_mounts_in(&nfs_body(fstype, &mnt, "/", "rw"));
        assert_eq!(
            parsed[0].2,
            TopdirKind::Remote,
            "{fstype} rw root=/ is Remote"
        );
        assert_eq!(
            mountinfo::topdir_mounts_in(&nfs_body(fstype, &mnt, "/", "ro"))[0].2,
            TopdirKind::None
        );
        assert_eq!(
            mountinfo::topdir_mounts_in(&nfs_body(fstype, &mnt, "/sub", "rw"))[0].2,
            TopdirKind::None
        );
    }
    for fstype in ["cifs", "smb3"] {
        assert_eq!(
            mountinfo::topdir_mounts_in(&nfs_body(fstype, &mnt, "/", "rw"))[0].2,
            TopdirKind::None
        );
    }

    // Replace topdir path does not accidentally turn on for NFS.
    test_set_mount_body(Some(nfs_body("nfs4", &mnt, "/", "rw")));
    let mut batch = Batch::read();
    assert!(
        !renames_to_topdir(&mut batch, &file),
        "nfs4 skips local topdir Trash"
    );
    assert!(
        rename_to_replace_topdir(&mut batch, &file, &mut std::collections::BTreeSet::new())
            .is_none(),
        "nfs4 skips local Replace topdir"
    );

    // Administrator sticky .Trash wins and does not create a redundant .Trash-UID beside it.
    let admin = d.dir("mnt/.Trash");
    std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o1777)).unwrap();
    test_set_mount_body(Some(nfs_body("nfs", &mnt, "/", "rw")));
    let (ok, failed, _) = trash_checked(std::slice::from_ref(&file), None).unwrap();
    assert_eq!((ok.len(), failed), (1, 0));
    let uid = crate::backend::manifestdir::current_uid();
    assert_eq!(resolve(&ok[0].uri).unwrap().path.parent().unwrap(), mnt.join(format!(".Trash/{uid}/files")));
    assert!(
        !mnt.join(format!(".Trash-{uid}")).exists(),
        "must not create redundant .Trash-UID"
    );
    restore(&ok[0]).expect("restore from admin .Trash succeeds");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "alpha");
}

#[test]
fn nfs_odd_names_folders_symlinks_collisions_and_missing_files() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-edges");
    let mnt = d.dir("mnt");
    d.dir("mnt/sub");
    test_set_mount_body(Some(nfs_body("nfs4", &mnt, "/", "rw")));

    let odd1 = d.file("mnt/sub/a b%20#?.txt", "odd1");
    let odd2 = d.file("mnt/sub/-dash 'q\"name.txt", "odd2");
    let odd3 = d.file("mnt/sub/cafe\u{00e9}.txt", "odd3");
    let folder = d.dir("mnt/sub/dir_with_files");
    d.file("mnt/sub/dir_with_files/inside.txt", "nested");
    let dangling = mnt.join("sub/dangling_link");
    std::os::unix::fs::symlink("/nonexistent/target/nowhere", &dangling).unwrap();
    let dup_a = d.file("mnt/sub/dup.txt", "first");
    d.dir("mnt/other");
    let dup_b = d.file("mnt/other/dup.txt", "second");
    let missing = mnt.join("sub/already_gone.txt");

    let items = vec![
        odd1.clone(),
        odd2.clone(),
        odd3.clone(),
        folder.clone(),
        dangling.clone(),
        dup_a.clone(),
        dup_b.clone(),
        missing,
    ];
    let (ok, failed, reason) = trash_checked(&items, None).expect("edge batch runs");
    assert_eq!(
        (ok.len(), failed, reason.as_str()),
        (7, 1, "those items are already gone")
    );

    let stored = |source: &Path| {
        let entry = ok.iter().find(|entry| entry.original == source).unwrap();
        resolve(&entry.uri).unwrap().path
    };
    assert!(stored(&dangling).symlink_metadata().unwrap().file_type().is_symlink());
    assert!(stored(&folder).join("inside.txt").is_file());
    assert_ne!(stored(&dup_a), stored(&dup_b));
    for entry in &ok {
        restore(entry).expect("restore edge item succeeds");
    }
    assert_eq!(std::fs::read_to_string(&odd1).unwrap(), "odd1");
    assert_eq!(std::fs::read_to_string(&odd2).unwrap(), "odd2");
    assert_eq!(std::fs::read_to_string(&odd3).unwrap(), "odd3");
    assert_eq!(
        std::fs::read_to_string(folder.join("inside.txt")).unwrap(),
        "nested"
    );
    assert_eq!(
        std::fs::read_link(&dangling).unwrap(),
        PathBuf::from("/nonexistent/target/nowhere")
    );
    assert_eq!(std::fs::read_to_string(&dup_a).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(&dup_b).unwrap(), "second");
}

// Stands in for a gio that refuses every item, and counts the items it was asked to move.
fn refusing_gio() -> Rc<RefCell<usize>> {
    let asked = Rc::new(RefCell::new(0));
    let seen = Rc::clone(&asked);
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            if args.contains(&"--list") {
                return Some(ok_output());
            }
            *seen.borrow_mut() += args.len() - 2;
            Some(std::process::Output {
                status: std::process::ExitStatus::from_raw(1 << 8),
                stdout: Vec::new(),
                stderr: b"gio: Trashing on system internal mounts is not supported\n".to_vec(),
            })
        }));
    });
    asked
}

fn own_trash(mount: &Path) -> PathBuf {
    let uid = crate::backend::manifestdir::current_uid();
    mount.join(format!(".Trash-{uid}"))
}

#[test]
fn a_remote_mount_gio_skips_or_cannot_vouch_for_stays_with_gio_and_undo_still_reads_it() {
    for fstype in ["nfs", "nfs4", "fuse.sshfs"] {
        let _clean = Cleanup;
        let d = TestDir::new("remote-notrash");
        let asked = refusing_gio();
        let at = d.join("mnt").display().to_string();
        let utab = format!("ID=9 SRC=srv:/x TARGET={at} ROOT=/ OPTS=x-gvfs-notrash\n");
        let fstab = format!("srv:/x {at} {fstype} rw,x-gvfs-notrash 0 0\n");
        // The last mount is a system path by GIO's rules and has no option at all.
        for (folder, tables) in [
            ("mnt", Some([utab.clone(), String::new()])),
            ("mnt", Some([String::new(), fstab])),
            ("mnt", None),
            (".gvfs", Some(Default::default())),
        ] {
            let mnt = d.dir(folder);
            let file = d.file(&format!("{folder}/a.txt"), "one");
            let body = nfs_body(fstype, &mnt, "/", "rw");
            test_set_mount_body(Some(body.clone()));
            let _iomount = crate::backend::iomount::test_hold_body(body);
            test_set_mount_options(tables.clone());
            let was = *asked.borrow();
            let (ok, failed, reason) = trash_checked(std::slice::from_ref(&file), None).unwrap();
            assert_eq!((ok.len(), failed), (0, 1), "{fstype} {folder} {tables:?}");
            assert!(reason.contains("system internal mounts"), "{reason}");
            assert_eq!(*asked.borrow(), was + 1, "gio decides");
            // The mover asks again for itself, so no caller can hand it such a path.
            let paths = std::slice::from_ref(&file);
            let moved = trash_sshfs_with_late(&mut Batch::read(), paths, &[0], None);
            assert_eq!((moved.entries.len(), moved.fallback), (0, vec![0]));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
            assert!(!own_trash(&mnt).exists(), "no Trash made");
        }

        // The option added after a move does not strand what that move took.
        let (mnt, file) = (d.join("mnt"), d.join("mnt/a.txt"));
        test_set_mount_body(Some(nfs_body(fstype, &mnt, "/", "rw")));
        test_set_mount_options(Some(Default::default()));
        let was = *asked.borrow();
        let (ok, failed, _) = trash_checked(std::slice::from_ref(&file), None).unwrap();
        assert_eq!((ok.len(), failed, *asked.borrow()), (1, 0, was));
        test_set_mount_options(Some([utab, String::new()]));
        restore(&ok[0]).expect("undo after the opt-out");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
    }
}

#[test]
fn a_remote_mount_on_a_system_path_is_left_to_gio() {
    let _clean = Cleanup;
    for fstype in ["nfs", "nfs4", "fuse.sshfs"] {
        for (mount, served) in [
            ("/mnt", false),
            ("/srv", false),
            ("/home", false),
            ("/media", false),
            ("/opt", false),
            ("/home/u/.gvfs", false),
            ("/mnt/nas", true),
            ("/srv/share", true),
            ("/home/u/.mnt/nas", true),
        ] {
            let mount = Path::new(mount);
            test_set_mount_body(Some(nfs_body(fstype, mount, "/", "rw")));
            let mut batch = Batch::read();
            let file = mount.join("sub/a.txt");
            assert_eq!(
                batch.remote_trash_mount(&file).as_deref(),
                served.then_some(mount),
                "{fstype} {mount:?}"
            );
            assert_eq!(
                batch.remote_mount(&file).as_deref(),
                Some(mount),
                "Undo still finds {fstype} {mount:?}"
            );
        }
    }
}

#[test]
fn a_home_trash_on_the_same_nfs_mount_takes_the_item_itself() {
    let _clean = Cleanup;
    let d = TestDir::new("nfs-home");
    let mnt = d.dir("mnt");
    let home = d.dir("mnt/user/.local/share/Trash");
    let files: Vec<PathBuf> = (0..3)
        .map(|i| d.file(&format!("mnt/user/f{i}.txt"), &format!("home-{i}")))
        .collect();
    hometrash::set_test_trash_root(Some(home.clone()));
    let body = nfs_body("nfs4", &mnt, "/", "rw");
    test_set_mount_body(Some(body.clone()));
    let _iomount = crate::backend::iomount::test_hold_body(body);
    let asked = refusing_gio();
    test_reset_list_calls();

    let (ok, failed, reason) = trash_checked(&files, None).unwrap();
    assert_eq!((ok.len(), failed, reason.as_str()), (3, 0, ""));
    assert_eq!(
        (*asked.borrow(), test_list_calls()),
        (0, 0),
        "no gio at all"
    );
    assert!(!own_trash(&mnt).exists(), "no second Trash on the mount");
    for (i, entry) in ok.iter().enumerate() {
        assert_eq!(entry.uri, format!("trash:///f{i}.txt"));
        let kept = std::fs::read_to_string(home.join(format!("files/f{i}.txt")));
        assert_eq!(kept.unwrap(), format!("home-{i}"));
    }

    // The same device under another mount point is refused before a folder is made there.
    let other = d.dir("other");
    let late = d.file("other/late.txt", "late");
    test_set_mount_body(Some(nfs_body("nfs4", &other, "/", "rw")));
    let mut batch = Batch::read();
    let moved = trash_sshfs_with_late(&mut batch, std::slice::from_ref(&late), &[0], None);
    assert_eq!((moved.entries.len(), moved.fallback), (0, vec![0]));
    assert!(late.is_file() && !own_trash(&other).exists());
}
