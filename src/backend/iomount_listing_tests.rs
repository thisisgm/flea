use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;

const TABLE: &str = r#"1 0 8:1 / / rw - ext4 /dev/a rw
2 1 0:5 / /proc rw - proc proc rw
3 1 8:2 / /home rw - ext4 /dev/b rw
4 3 0:45 / /home/gm/My\040NAS rw - nfs server:/share rw
5 4 8:3 / /home/gm/My\040NAS/disk rw - ext4 /dev/c rw
6 3 0:46 / /home/gmail rw - nfs server:/mail rw
7 1 0:47 / /srv rw - fuse.sshfs host: rw
8 4 0:48 / /home/gm/My\040NAS/disk rw - fuse.sshfs host: rw
"#;

#[test]
fn ask_mounts_answers_every_path_under_the_folder_as_the_whole_table_does() {
    let (tx, _rx) = crate::backend::events::channel();
    let table = Arc::new(MountTable::parse_shared(Arc::from(TABLE)));
    let ask = Ask::new(
        "/home/gm",
        false,
        r#"{"c":"list","path":"/home/gm"}"#,
        Arc::new(Db::load()),
        -1,
        tx,
        Default::default(),
        Some(table),
    );
    let mounts = ask.mounts();
    for path in [
        "a",
        "a/b",
        "My NAS",
        "My NAS/x",
        "My NAS/disk",
        "My NAS/disk/y",
        "My NASA",
    ] {
        let path = Path::new("/home/gm").join(path);
        assert_eq!(
            (
                crate::backend::iomount::mount_key_in(&path, mounts),
                crate::backend::iomount::is_remote_in(&path, mounts),
            ),
            (
                crate::backend::iomount::mount_key(&path, TABLE),
                crate::backend::iomount::is_remote(&path, TABLE),
            ),
            "{}",
            path.display()
        );
    }
}

// B3: open-in-place under a linked folder (~/nas -> /mnt/nas, ~/m -> /mnt with nas inside,
// or a child link ~/nas inside /home/gm) must see the remote mount and never readlink inside it.
#[test]
fn b3_list_open_through_symlink_keeps_remote_guard_and_stops_before_server() {
    let d = TestDir::new("iomount-listing-b3");
    let remote = d.dir("remote");
    let sub = d.dir("remote/sub");
    let _file = d.file("remote/sub/a.txt", "a");
    let nas_link = d.join("nas");
    symlink(&remote, &nas_link).unwrap();

    let mnt = d.dir("mnt");
    let mnt_nas = d.dir("mnt/nas");
    let _mfile = d.file("mnt/nas/b.txt", "b");
    let m_link = d.join("m");
    symlink(&mnt, &m_link).unwrap();

    let home = d.dir("home");
    let child_nas = home.join("nas");
    symlink(&remote, &child_nas).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw
         2 1 0:40 / {} rw - fuse.sshfs host:/nas rw
         3 1 0:41 / {} rw - fuse.sshfs host:/mntnas rw
",
        remote.display(),
        mnt_nas.display()
    );
    let _held = crate::backend::iomount::test_hold_body(body);
    let mime = Arc::new(Db::load());

    // Case 1: base is ~/nas -> /mnt/nas, open in place ~/nas/sub.
    let (tx, _rx) = crate::backend::events::channel();
    let ask_nas = Ask::new(
        &nas_link.to_string_lossy(),
        false,
        &format!(r#"{{"c":"list","path":"{}","outlinePaths":["{}"]}}"#, nas_link.display(), nas_link.join("sub").display()),
        Arc::clone(&mime),
        -1,
        tx,
        Default::default(),
        None,
    );
    crate::backend::mountinfo::test_reset_link_reads();
    assert!(
        crate::backend::iomount::is_remote_in(&nas_link.join("sub"), ask_nas.mounts()),
        "~/nas/sub must classify as remote against Ask's mount table"
    );
    let (out, was_remote) = list_open(&nas_link.join("sub"), &ask_nas).expect("list_open on ~/nas/sub");
    assert!(was_remote, "list_open on ~/nas/sub must run bounded as remote");
    assert_eq!(out.listing.len(), 1);
    assert!(
        crate::backend::mountinfo::test_link_reads()
            .iter()
            .all(|p| !p.starts_with(&remote)),
        "no readlink may land inside remote server: {:?}",
        crate::backend::mountinfo::test_link_reads()
    );
    assert!(sub.exists());

    // With remote marked stuck, list_open refuses immediately without touching the server.
    {
        let _stuck = crate::backend::iomount::test_hold_stuck(remote.clone());
        let Err(err) = list_open(&nas_link.join("sub"), &ask_nas) else { panic!("expected stuck refusal"); };
        assert!(err.error.msg.contains("not responding"), "{}", err.error.msg);
    }

    // Case 2: base is ~/m -> /mnt, open in place ~/m/nas where /mnt/nas is sshfs.
    let (tx, _rx) = crate::backend::events::channel();
    let ask_m = Ask::new(
        &m_link.to_string_lossy(),
        false,
        &format!(r#"{{"c":"list","path":"{}","outlinePaths":["{}"]}}"#, m_link.display(), m_link.join("nas").display()),
        Arc::clone(&mime),
        -1,
        tx,
        Default::default(),
        None,
    );
    crate::backend::mountinfo::test_reset_link_reads();
    let (_, was_remote) = list_open(&m_link.join("nas"), &ask_m).expect("list_open on ~/m/nas");
    assert!(was_remote, "list_open on ~/m/nas must run bounded as remote");
    assert!(
        crate::backend::mountinfo::test_link_reads()
            .iter()
            .all(|p| !p.starts_with(&mnt_nas)),
        "no readlink may land inside /mnt/nas: {:?}",
        crate::backend::mountinfo::test_link_reads()
    );

    // Case 3: base is plain local /home/gm with child symlink ~/nas -> /mnt/nas open in place.
    let (tx, _rx) = crate::backend::events::channel();
    let ask_home = Ask::new(
        &home.to_string_lossy(),
        false,
        &format!(r#"{{"c":"list","path":"{}","outlinePaths":["{}"]}}"#, home.display(), child_nas.display()),
        mime,
        -1,
        tx,
        Default::default(),
        None,
    );
    crate::backend::mountinfo::test_reset_link_reads();
    let (_, was_remote) = list_open(&child_nas, &ask_home).expect("list_open on child symlink");
    assert!(was_remote, "list_open on child symlink to remote must run bounded");
    assert!(
        crate::backend::mountinfo::test_link_reads()
            .iter()
            .all(|p| !p.starts_with(&remote)),
        "no readlink may land inside remote via child symlink: {:?}",
        crate::backend::mountinfo::test_link_reads()
    );
}
