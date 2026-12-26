use super::super::{self as mountinfo, MountTable};
use crate::backend::{iomount, testdir::TestDir, walkmounts};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn row(id: usize, at: &Path, fstype: &str) -> String {
    format!(
        "{id} 1 0:{id} / {} rw - {fstype} src:{id} rw\n",
        at.display()
    )
}

#[test]
fn links_to_remote_mounts_match_direct_paths_without_reading_inside_remote() {
    let d = TestDir::new("mount-links-remote");
    let remote = d.dir("remote");
    let far = d.dir("far");
    let inner = remote.join("inner");
    symlink(&far, &inner).unwrap();
    let near = d.join("near");
    symlink(&remote, &near).unwrap();
    let chained = d.join("chained");
    symlink(Path::new("near/inner"), &chained).unwrap();
    let sub = d.dir("sub");
    let rel = sub.join("rel");
    symlink(Path::new("../near"), &rel).unwrap();
    let dead_remote = d.join("dead_remote");
    symlink(remote.join("missing/leaf"), &dead_remote).unwrap();
    let dead_local = d.join("dead_local");
    symlink(d.join("no_such_dir/leaf"), &dead_local).unwrap();
    let (loop_a, loop_b) = (d.join("loop_a"), d.join("loop_b"));
    symlink(&loop_b, &loop_a).unwrap();
    symlink(&loop_a, &loop_b).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n{}{}",
        row(20, &remote, "fuse.sshfs"),
        row(21, &far, "fuse.sshfs")
    );
    let table = MountTable::parse(&body);

    for path in [
        remote.join("inner/x"),
        near.join("x"),
        near.join("inner/x"),
        near.join("not_created_yet/file.txt"),
        chained.join("x"),
        rel.join("x"),
        sub.join("../near/x"),
        dead_remote.clone(),
        dead_remote.join("child"),
    ] {
        super::test_reset_link_reads();
        assert!(
            table.is_remote(&path),
            "table.is_remote: {}",
            path.display()
        );
        assert_eq!(table.mount_key(&path).as_ref(), remote.as_path());
        let (key, is_rem) = table.classify_io(&path);
        assert!(is_rem && key.as_ref() == remote.as_path());
        assert!(iomount::is_remote(&path, &body));
        assert_eq!(iomount::mount_key(&path, &body), remote);
        let reads = super::test_link_reads();
        assert!(
            reads.iter().all(|p| !p.starts_with(&remote)),
            "read_link must never touch remote mount for {}: {reads:?}",
            path.display()
        );
    }

    for local in [
        sub.join("plain"),
        sub.join("not_created_yet/file.txt"),
        dead_local,
        loop_a.join("x"),
    ] {
        assert!(
            !table.is_remote(&local),
            "must stay local: {}",
            local.display()
        );
        assert!(!iomount::is_remote(&local, &body));
    }
}

#[test]
fn link_chain_respects_forty_hop_limit_and_stops_on_forty_first() {
    let d = TestDir::new("mount-links-40");
    let remote = d.dir("remote");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n{}",
        row(30, &remote, "nfs4")
    );
    let table = MountTable::parse(&body);

    let mut target = remote.clone();
    for i in (1..=41).rev() {
        let name = format!("l{i:02}");
        let link = d.join(&name);
        symlink(&target, &link).unwrap();
        target = link;
    }
    assert!(
        table.is_remote(&d.join("l02/file")),
        "40 hops must reach remote"
    );
    assert!(!table.is_remote(&d.join("l01/file")), "41 hops must stop");
}

#[test]
fn links_to_autofs_never_call_read_link_on_the_automount_point() {
    let d = TestDir::new("mount-links-autofs");
    let auto_mp = d.dir("auto");
    let link = d.join("to_auto");
    symlink(&auto_mp, &link).unwrap();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n{}",
        row(40, &auto_mp, "autofs")
    );
    let table = MountTable::parse(&body);

    for path in [link.clone(), link.join("child"), auto_mp.join("child")] {
        super::test_reset_link_reads();
        assert_eq!(
            table.enclosing_spelled(&path).map(|e| e.fstype()),
            Some("autofs")
        );
        assert_eq!(
            mountinfo::mount_type_in(&path, &body).as_deref(),
            Some("autofs")
        );
        let reads = super::test_link_reads();
        assert!(
            reads.iter().all(|p| !p.starts_with(&auto_mp)),
            "read_link must never touch autofs point for {}: {reads:?}",
            path.display()
        );
    }
}

#[test]
fn stuck_server_mark_and_repointed_link_share_the_same_mount_key() {
    let d = TestDir::new("mount-links-stuck-repoint");
    let remote = d.dir("remote");
    let local = d.dir("local");
    let link = d.join("share");
    symlink(&remote, &link).unwrap();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n{}",
        row(50, &remote, "fuse.sshfs")
    );
    let table = MountTable::parse(&body);

    iomount::mark_stuck(&remote);
    let mounts = walkmounts::remote_mounts_under(&link.join("sub"), &body);
    assert_eq!(mounts, vec![remote.clone()]);
    assert_eq!(walkmounts::stuck_among(&mounts), Some(remote.clone()));
    let err = iomount::call_in(&link.join("file"), &table, "test", || 1).unwrap_err();
    assert!(err.msg.contains("is not responding"), "{}", err.msg);
    iomount::clear_stuck(&remote);

    std::fs::remove_file(&link).unwrap();
    symlink(&local, &link).unwrap();
    assert!(!table.is_remote(&link.join("file")));
    assert_ne!(
        table.mount_key(&link.join("file")).as_ref(),
        remote.as_path()
    );

    std::fs::remove_file(&link).unwrap();
    symlink(&remote, &link).unwrap();
    assert!(table.is_remote(&link.join("file")));
    assert_eq!(
        table.mount_key(&link.join("file")).as_ref(),
        remote.as_path()
    );
}

#[test]
fn gvfs_and_eject_volume_checks_follow_links_without_reading_remote() {
    let d = TestDir::new("mount-links-gvfs-eject");
    let remote = d.dir("nas");
    let link = d.join("my_nas");
    symlink(&remote, &link).unwrap();
    let gvfs_target = PathBuf::from("/run/user/1000/gvfs/sftp:host=box/work");
    let gvfs_link = d.join("sftp");
    symlink(&gvfs_target, &gvfs_link).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n{}",
        row(60, &remote, "fuse.sshfs")
    );
    let table = MountTable::parse(&body);
    let direct_gvfs = gvfs_target.join("doc.txt");
    let linked_gvfs = gvfs_link.join("doc.txt");
    assert!(table.is_remote(&linked_gvfs));
    assert_eq!(table.mount_key(&linked_gvfs), table.mount_key(&direct_gvfs));
    assert_eq!(
        iomount::mount_key(&linked_gvfs, &body),
        iomount::mount_key(&direct_gvfs, &body)
    );

    assert!(flea::mount_table::path_under_volume_in(
        &link.join("sub").to_string_lossy(),
        &remote.to_string_lossy(),
        &body,
    ));
    assert!(!flea::mount_table::path_under_volume_in(
        &d.join("plain").to_string_lossy(),
        &remote.to_string_lossy(),
        &body,
    ));
}

#[test]
fn thumbreq_batch_and_searchwalkread_resolve_once_not_per_row() {
    use crate::backend::{
        aliases::Aliases,
        state::{State, Tables},
        thumbcache::Cache,
        thumbreq::{self, identity::Options},
        thumbs::Pool,
        thumbspec::Thumbnailers,
    };

    let d = TestDir::new("mount-links-hotpaths");
    let remote = d.dir("remote");
    let link = d.join("nas");
    symlink(&remote, &link).unwrap();
    let auto_mp = d.dir("auto");
    let auto_link = d.join("to_auto");
    symlink(&auto_mp, &auto_link).unwrap();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n{}{}",
        row(70, &remote, "fuse.sshfs"),
        row(71, &auto_mp, "autofs")
    );

    let reader = crate::backend::searchwalkread::Reader::new(&body);
    assert!(reader.is_autofs(&auto_link));
    let root_class = reader.class(&link, None);
    assert_eq!(root_class, Some((remote.clone(), false)));
    super::test_reset_link_reads();
    for i in 0..50 {
        assert_eq!(
            reader.class(&link.join(format!("sub{i}")), Some(&root_class)),
            Some((remote.clone(), false))
        );
    }
    assert!(
        super::test_link_reads().is_empty(),
        "searchwalkread must do 0 link reads per subdir"
    );

    let _hold = iomount::test_hold_body(body);
    let _stuck = iomount::test_hold_stuck(remote.clone());
    let (events, _rx) = crate::backend::events::channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
    st.base = link.clone();
    let rows: Vec<usize> = (0..50).collect();
    for i in &rows {
        st.listing.push(&format!("f{i:02}.png"), false);
    }
    let tb = Tables::load();
    let (done_tx, _done_rx) = std::sync::mpsc::channel();
    let cache_dir = d.dir("cache");
    let aliases = std::sync::Arc::new(Aliases::from_str(""));
    let specs = std::sync::Arc::new(Thumbnailers::from_entries(&[], &aliases));
    let pool = Pool::new(1, done_tx, cache_dir.clone(), aliases, specs);
    let cache = Cache::at(cache_dir);
    let mut out = Vec::new();
    super::test_reset_link_reads();
    thumbreq::thumb_rows(
        &mut out,
        &rows,
        &mut st,
        &tb,
        &pool,
        &cache,
        Options {
            cache_only: false,
            refresh: false,
            identity: None,
        },
    );
    let reads = super::test_link_reads();
    assert!(
        reads.len() < 15,
        "base folder must resolve once per batch: got {} reads",
        reads.len()
    );
    assert!(reads.iter().all(|p| !p.starts_with(&remote)));
}

#[test]
fn volume_lookup_decodes_non_utf8_wire_paths_before_reading_links() {
    use flea::bytename::ExactText as _;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let d = TestDir::new("mount-links-non-utf8-vol");
    let vol_name = OsString::from_vec(b"vol\xff".to_vec());
    let vol = d.path().join(&vol_name);
    std::fs::create_dir(&vol).unwrap();
    let other = d.dir("other");
    let link_in = d.path().join(OsString::from_vec(b"link\xfe".to_vec()));
    let link_out = d.path().join(OsString::from_vec(b"out\xfd".to_vec()));
    symlink(&vol, &link_in).unwrap();
    symlink(&other, &link_out).unwrap();

    // Mountinfo octal-escapes non-ASCII bytes; use a plain root mount so VolumeLookup walks local symlinks.
    let body = "1 0 8:1 / / rw - ext4 /dev/a rw\n";
    let lookup = flea::mount_table::VolumeLookup::parse(body);

    let vol_wire = vol.exact_text();
    let link_in_wire = link_in.exact_text();
    let child_in = link_in.join("file.txt");
    let child_in_wire = child_in.exact_text();
    let link_out_wire = link_out.exact_text();

    assert!(
        link_in_wire.contains('\0') && vol_wire.contains('\0'),
        "wire texts must carry bytename encoding"
    );
    assert!(
        lookup.contains(&link_in_wire, &vol_wire),
        "non-UTF-8 symlink into non-UTF-8 volume must match"
    );
    assert!(
        lookup.contains(&child_in_wire, &vol_wire),
        "child beneath non-UTF-8 symlink into volume must match"
    );
    assert!(
        !lookup.contains(&link_out_wire, &vol_wire),
        "non-UTF-8 symlink outside volume must not match"
    );
}
