use super::MountTable;
use crate::backend::{
    extclass, fsinfo, iomount, jobwork, listpaths, mountinfo, ops, testdir::TestDir,
    undo::ItemIdentity,
};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn row(id: u32, mount: &Path, fstype: &str) -> String {
    format!("{id} 1 0:{id} / {} rw - {fstype} src rw
", mount.display())
}

// B2: non-following operations on ~/nas itself stay local while /mnt/nas is marked stuck,
// while entering ~/nas/file resolves into /mnt/nas and refuses immediately.
#[test]
fn b2_nofollow_link_ops_stay_local_when_target_mount_is_stuck() {
    let d = TestDir::new("mount-links-b2-nofollow");
    let remote = d.dir("remote");
    let _inside = d.file("remote/file.txt", "x");
    let link = d.join("nas");
    symlink(&remote, &link).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw
{}",
        row(40, &remote, "fuse.sshfs")
    );
    let _body = iomount::test_hold_body(body.clone());
    let _stuck = iomount::test_hold_stuck(remote.clone());

    assert!(
        ItemIdentity::inspect(&link).is_ok(),
        "lstat on the link itself must stay local while its target mount is stuck"
    );
    let inside_err = ItemIdentity::inspect(&link.join("file.txt")).unwrap_err();
    assert!(
        inside_err.msg.contains("not responding"),
        "a path below the link must stay remote: {}",
        inside_err.msg
    );

    // jobwork::capture pins the link itself, never silently dropping it.
    let pinned = jobwork::capture(&[
        link.to_string_lossy().into_owned(),
        link.join("file.txt").to_string_lossy().into_owned(),
    ]);
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].path, link);

    let (listing, _) = listpaths::listing_of(&[
        link.to_string_lossy().into_owned(),
        link.join("file.txt").to_string_lossy().into_owned(),
    ]);
    assert_eq!(listing.len(), 2, "silence does not mean the remote entry is gone");
    assert!(listing.spans[0].is_symlink(), "the local link itself was read");
    assert!(listing.name(1).ends_with("/nas/file.txt"));

    // Rename of the link itself and undo of that rename both succeed while the server is stuck.
    let (renamed, steps) = ops::rename(&link, "nas_renamed").expect("rename of local link");
    assert_eq!(renamed, d.join("nas_renamed"));
    assert!(renamed.symlink_metadata().unwrap().file_type().is_symlink());
    assert!(link.symlink_metadata().is_err());
    assert_eq!(steps.len(), 1);
    assert!(
        ItemIdentity::inspect(&renamed).is_ok(),
        "inspecting renamed link must stay local"
    );
    crate::backend::undo::reverse(&steps[0]).expect("undo of local link rename while server stuck");
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert!(renamed.symlink_metadata().is_err());

    // Trailing slash follows the link (POSIX lstat semantics), so it is remote.
    let trailing = std::path::PathBuf::from(format!("{}/", link.display()));
    assert!(
        ItemIdentity::inspect(&trailing).is_err(),
        "trailing slash follows the symlink into the stuck server"
    );
}

// S5: read-only reason for trashing a link judges the link's own mount, not its target's.
#[test]
fn s5_read_only_nofollow_judges_link_mount_not_target() {
    let d = TestDir::new("mount-links-s5-ro");
    let rw_dir = d.dir("rw");
    let ro_dir = d.dir("ro");
    let link_to_ro = rw_dir.join("to_ro");
    let link_to_rw = ro_dir.join("to_rw");
    symlink(&ro_dir, &link_to_ro).unwrap();
    symlink(&rw_dir, &link_to_rw).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw
         2 1 8:2 / {} rw,nosuid - ext4 /dev/sdb1 rw
         3 1 8:3 / {} ro,nosuid - ext4 /dev/sdc1 ro
",
        rw_dir.display(),
        ro_dir.display()
    );
    assert!(
        !mountinfo::is_read_only_nofollow_in(&link_to_ro, &body),
        "link on writable drive pointing to ro mount is on a writable drive"
    );
    assert!(
        mountinfo::is_read_only_nofollow_in(&link_to_rw, &body),
        "link on ro drive pointing to writable mount is on a read-only drive"
    );
}

// S1: indirect autofs parent (/home autofs, /home/gm ext4) does not stop the walk into /home/gm,
// while an unmounted autofs child (/home/other) and a direct idle autofs trigger still stop.
#[test]
fn s1_autofs_parent_passes_through_deeper_local_mount_and_stops_idle_triggers() {
    let d = TestDir::new("mount-links-s1-autofs");
    let home = d.dir("home");
    let gm = d.dir("home/gm");
    let unmounted = d.dir("home/other");
    let direct_auto = d.dir("auto");
    let remote = d.dir("remote");
    let link = gm.join("nas");
    let auto_link = gm.join("to_auto");
    symlink(&remote, &link).unwrap();
    symlink(&direct_auto, &auto_link).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw
{}51 50 0:51 / {} rw - ext4 src rw\n{}{}",
        row(50, &home, "autofs"),
        gm.display(),
        row(52, &direct_auto, "autofs"),
        row(53, &remote, "fuse.sshfs"),
    );
    let table = MountTable::parse(&body);

    super::test_reset_link_reads();
    assert!(
        table.is_remote(&link),
        "link inside local home under autofs parent must resolve to remote"
    );
    assert_eq!(table.mount_key(&link).as_ref(), remote.as_path());
    assert!(iomount::is_remote(&link, &body));
    assert!(
        super::test_link_reads().iter().all(|p| !p.starts_with(&remote)),
        "no readlink may land inside remote"
    );

    // extclass regression: must classify as network without statfs or reads inside remote.
    extclass::test_reset_link_reads();
    fsinfo::test_reset_statfs();
    assert_eq!(extclass::classify_in(&link, &body), "network");
    assert_eq!(
        fsinfo::statfs_calls(),
        0,
        "extclass must not statfs a link into sshfs under an autofs /home"
    );
    assert!(extclass::test_link_reads()
        .iter()
        .all(|p| !p.starts_with(&remote)));

    // Unmounted indirect autofs child stops before touching /home/other.
    super::test_reset_link_reads();
    let unmounted_path = unmounted.join("nas");
    assert_eq!(table.resolve_path(&unmounted_path).as_ref(), unmounted_path.as_path());
    assert!(
        super::test_link_reads()
            .iter()
            .all(|p| !p.starts_with(&unmounted)),
        "idle indirect autofs entry must not be touched: {:?}",
        super::test_link_reads()
    );

    // Direct idle autofs trigger still stops without readlink inside it.
    super::test_reset_link_reads();
    assert_eq!(
        table.resolve_path(&auto_link.join("sub")).as_ref(),
        direct_auto.join("sub").as_path()
    );
    assert!(
        super::test_link_reads()
            .iter()
            .all(|p| !p.starts_with(&direct_auto)),
        "direct idle autofs trigger must not be touched: {:?}",
        super::test_link_reads()
    );

    // VolumeLookup also passes through autofs parent into deeper local mount.
    let lookup = flea::mount_table::VolumeLookup::parse(&body);
    assert!(lookup.contains(
        &link.join("file.txt").to_string_lossy(),
        &remote.to_string_lossy()
    ));
}

// S4 + S2: empty/unreadable mount table fails closed with zero readlink calls.
#[test]
fn s4_empty_mount_table_skips_link_walk_completely() {
    let d = TestDir::new("mount-links-s4-empty");
    let target = d.dir("target");
    let link = d.join("link");
    symlink(&target, &link).unwrap();

    let empty = MountTable::empty();
    super::test_reset_link_reads();
    assert_eq!(empty.resolve_path(&link).as_ref(), link.as_path());
    assert_eq!(empty.resolve_nofollow(&link).as_ref(), link.as_path());
    assert_eq!(mountinfo::resolve_in(&link, "").as_ref(), link.as_path());
    assert_eq!(
        mountinfo::resolve_nofollow_in(&link, "").as_ref(),
        link.as_path()
    );
    assert_eq!(
        mountinfo::resolve_in_mounts(&link, &[]).as_ref(),
        link.as_path()
    );
    assert!(!iomount::is_remote(&link, ""));
    assert!(
        super::test_link_reads().is_empty(),
        "empty mount table must do 0 readlink calls, got {:?}",
        super::test_link_reads()
    );

    extclass::test_reset_link_reads();
    assert_eq!(extclass::resolved_in(&link, ""), link);
    assert_eq!(extclass::resolved_in_table(&link, &empty), link);
    assert!(
        extclass::test_link_reads().is_empty(),
        "extclass with empty mount table must do 0 readlink calls"
    );

    // S2/S4 VolumeLookup: direct lexical match still returns true, symlink check fails closed.
    let empty_lookup = flea::mount_table::VolumeLookup::parse("");
    assert!(empty_lookup.contains(
        &target.join("a").to_string_lossy(),
        &target.to_string_lossy()
    ));
    assert!(!empty_lookup.contains(
        &link.join("a").to_string_lossy(),
        &target.to_string_lossy()
    ));
}

// S7: pending_on_any keys source items without following a final link while destinations still follow links.
#[test]
fn s7_pending_on_any_distinguishes_link_items_from_writes_through_the_link() {
    use crate::backend::opsdispatch::{pending_on_any, Ops, SlowClaim};
    use std::sync::mpsc;

    let d = TestDir::new("mount-links-s7-pending");
    let remote = d.dir("remote");
    let local_dest = d.dir("dest");
    let link = d.join("nas");
    symlink(&remote, &link).unwrap();

    let body = format!("1 0 8:1 / / rw - ext4 /dev/root rw\n{}", row(40, &remote, "fuse.sshfs"));
    let _body = iomount::test_hold_body(body.clone());
    let (tx, _rx) = mpsc::channel();
    let mut ops = Ops::new(tx);

    // A slow write running inside the server holds a claim on `remote`.
    ops.pending.push(SlowClaim {
        id: 1,
        path: remote.to_string_lossy().into_owned(),
        mount: remote.clone(),
    });
    assert!(
        !pending_on_any(&ops, std::slice::from_ref(&link), &[]),
        "a slow write on the server must not block trashing/copying the local link itself"
    );
    assert!(
        !pending_on_any(&ops, std::slice::from_ref(&link), &[d.path().to_path_buf()]),
        "a slow write on the server must not block renaming the local link in its local parent"
    );
    assert!(
        pending_on_any(&ops, &[], std::slice::from_ref(&link)),
        "a write going through the link (destination/mkdir/newFile) must still wait on the server claim"
    );
    assert!(
        pending_on_any(&ops, &[link.join("file.txt")], &[]),
        "an item inside the linked server must still wait on the server claim"
    );

    // A pending rename of the link itself holds a claim on the link's own local mount (mount_key_nofollow).
    ops.pending.clear();
    let local_mount = iomount::mount_key_nofollow(&link, &body);
    assert_ne!(local_mount, remote);
    ops.pending.push(SlowClaim {
        id: 2,
        path: link.to_string_lossy().into_owned(),
        mount: local_mount,
    });
    assert!(
        pending_on_any(&ops, std::slice::from_ref(&link), &[]),
        "a pending rename of the link must hold back trash of that same link"
    );
    assert!(
        pending_on_any(&ops, std::slice::from_ref(&link), &[local_dest]),
        "a pending rename of the link must hold back copy of that same link"
    );
}

// Greptile P1 5053345942: thumb_rows rechecks a cached parent link after a remote row blocks/runs.
#[test]
fn thumb_rows_rechecks_repointed_parent_symlink_after_remote_row() {
    use crate::backend::aliases::Aliases;
    use crate::backend::archive::Formats;
    use crate::backend::events::channel;
    use crate::backend::icons::Names;
    use crate::backend::kind::Kinds;
    use crate::backend::listing::Listing;
    use crate::backend::mime::Db;
    use crate::backend::state::{State, Tables};
    use crate::backend::thumbcache::Cache;
    use crate::backend::thumbreq::thumb_rows;
    use crate::backend::thumbs::Pool;
    use crate::backend::thumbspec::Thumbnailers;
    use std::cell::RefCell;
    use std::io::Write;
    use std::sync::Arc;

    let d = TestDir::new("thumb-repoint-parent");
    let local = d.dir("local");
    let remote = d.dir("remote");
    d.file("remote/first.jpg", "jpeg");
    d.file("remote/photo.jpg", "jpeg");
    symlink(remote.join("first.jpg"), local.join("first.jpg")).unwrap();
    let parent_link = d.join("dir");
    symlink(&local, &parent_link).unwrap();

    let body = format!("1 0 8:1 / / rw - ext4 /dev/root rw\n{}", row(40, &remote, "fuse.sshfs"));
    let _body = iomount::test_hold_body(body);
    let _stuck = iomount::test_hold_stuck(remote.clone());

    let aliases = Arc::new(Aliases::load());
    let thumbs = Arc::new(Thumbnailers::from_entries(
        &[(
            "t.thumbnailer".to_string(),
            "[Thumbnailer Entry]\nExec=/usr/bin/false %i %o %s\nMimeType=image/jpeg;\n".to_string(),
        )],
        &aliases,
    ));
    let tb = Tables {
        mime: Arc::new(Db::load()).into(),
        icons: Arc::new(Names::load()).into(),
        aliases: aliases.into(),
        thumbs: thumbs.into(),
        kinds: RefCell::new(Kinds::new()),
        formats: Arc::new(Formats::probe()).into(),
    };
    let (events, _) = channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
    st.base = parent_link.clone();
    let mut l = Listing::new();
    l.push("first.jpg", false);
    l.push("photo.jpg", false);
    st.listing = l;
    let pool = Pool::idle();
    let cache = Cache::at(d.join("cache"));

    // Repoint the cached parent symlink to the stuck remote mount right after row 0 answers.
    struct RepointAfterFirst {
        buf: Vec<u8>,
        repointed: bool,
        link: PathBuf,
        target: PathBuf,
        tmp: PathBuf,
    }
    impl Write for RepointAfterFirst {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.buf.extend_from_slice(data);
            if !self.repointed && self.buf.contains(&b'\n') {
                self.repointed = true;
                symlink(&self.target, &self.tmp)?;
                std::fs::rename(&self.tmp, &self.link)?;
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut out = RepointAfterFirst {
        buf: Vec::new(),
        repointed: false,
        link: parent_link,
        target: remote,
        tmp: d.join("dir.new"),
    };
    thumb_rows(&mut out, &[0, 1], &mut st, &tb, &pool, &cache, false);

    assert!(out.repointed, "row 0 must answer before row 1 runs");
    assert_eq!(
        st.outstanding, 0,
        "row 1 must see the repointed stuck remote parent and never stat/queue it inline"
    );
    assert!(
        pool.cancel_all().is_empty(),
        "no decode job may be queued for the repointed remote row"
    );
}
