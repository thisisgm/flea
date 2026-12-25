use super::tests::{archive_work, copy_work, make_ops, push_job, s};
use super::*;
use crate::backend::archivework::workhome;
use crate::backend::jobs::State;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;
use std::sync::Arc;

struct ProbeGuard;

impl ProbeGuard {
    fn forbid(prefix: PathBuf) -> Self {
        walk::set_forbid_probe(Some(prefix));
        Self
    }
}

impl Drop for ProbeGuard {
    fn drop(&mut self) {
        walk::set_forbid_probe(None);
    }
}

struct WorkHomeGuard;

impl Drop for WorkHomeGuard {
    fn drop(&mut self) {
        workhome::test_force_off_mount(None);
        workhome::test_local_roots(None);
    }
}

#[test]
fn autofs_paths_refuse_without_probing_beneath_the_automount_boundary() {
    let d = TestDir::new("opscope-autofs");
    let (mnt, home, src, dst, other) = (
        d.dir("mnt"),
        d.dir("home"),
        d.dir("src"),
        d.dir("dst"),
        d.dir("other"),
    );
    let _src_file = d.file("src/a.txt", "a");
    let auto_dir = d.dir("mnt/auto");
    let _auto_sub = d.dir("mnt/auto/sub");
    let auto_upper = d.dir("mnt/Auto");
    let auto4_dir = d.dir("mnt/auto4");
    let _auto4_sub = d.dir("mnt/auto4/sub");
    // Hard-linked trap file beneath autofs: any lstat_id(..., true) would also trip on nlink > 1.
    let trap = d.file("mnt/auto/sub/trap.txt", "trap");
    std::fs::hard_link(&trap, other.join("trap_hardlink.txt")).unwrap();
    // Symlink trap beneath autofs pointing to an unrelated local dir: following it would wrongly allow.
    symlink(&other, auto_dir.join("link")).unwrap();

    let mnt_canon = mnt.canonicalize().unwrap();
    let auto_canon = auto_dir.canonicalize().unwrap();
    let auto4_canon = auto4_dir.canonicalize().unwrap();
    let nas_mnt = mnt_canon.join("nas");
    let home_to_auto = home.join("to_auto");
    let home_nas = home.join("nas");
    symlink(auto_canon.join("sub"), &home_to_auto).unwrap();
    symlink(&nas_mnt, &home_nas).unwrap();

    let table = MountTable::parse(&format!(
        concat!(
            "1 0 8:1 / / rw - ext4 /dev/vda rw\n",
            "2 1 0:42 / {} rw - autofs systemd-1 rw\n",
            "3 1 0:43 / {} rw - autofs4 systemd-1 rw\n",
            "4 1 0:91 / {} rw - fuse.sshfs host:/nas rw\n",
        ),
        auto_canon.display(),
        auto4_canon.display(),
        nas_mnt.display(),
    ));

    let _guard = ProbeGuard::forbid(auto_canon.clone());

    assert!(walk::walk_path(&auto_canon, &table).is_err());
    assert!(walk::walk_path(&auto_canon.join("sub"), &table).is_err());
    assert!(walk::walk_path(&auto_canon.join("link"), &table).is_err());
    assert!(walk::walk_path(&home_to_auto, &table).is_err());
    assert!(walk::resolve_dir(&auto_canon.join("sub"), &table).is_err());
    assert!(walk::resolve_dir(&auto_canon.join("link"), &table).is_err());
    assert!(walk::is_remote_or_present(&auto_canon.join("missing"), &table));
    assert!(walk::is_remote_or_present(&home_to_auto, &table));

    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![src.join("a.txt")], dst.clone(), false)),
    );
    // Actions under autofs, via a symlink inside autofs, via a symlink into autofs, or targeting
    // the direct autofs mountpoint itself must all refuse without probing beneath the boundary.
    assert!(blocks_in(&ops, (&auto_canon.join("sub"), None, Some("fresh"), None), &table));
    assert!(blocks_in(&ops, (&auto_canon.join("link"), None, Some("fresh"), None), &table));
    assert!(blocks_in(&ops, (&home_to_auto, None, Some("fresh"), None), &table));
    assert!(blocks_in(&ops, (&mnt_canon, Some(&auto_canon), Some("auto2"), None), &table));
    assert!(blocks_in(&ops, (&mnt_canon, None, Some("auto"), None), &table));
    assert!(blocks_in(&ops, (&auto4_canon.join("sub"), None, Some("fresh"), None), &table));
    // Unrelated local directories stay allowed even when autofs mounts exist in the table.
    assert!(!blocks_in(&ops, (&other, None, Some("fresh"), None), &table));

    // A job whose source is a direct autofs mountpoint fails closed in Gate::dir_conflicts without lstat.
    let mut direct_job = make_ops();
    push_job(
        &mut direct_job,
        2,
        "copy",
        State::Running,
        Some(copy_work(vec![auto_canon.clone()], dst.clone(), false)),
    );
    assert!(blocks_in(&direct_job, (&other, None, Some("fresh"), None), &table));
    assert!(blocks_in(&direct_job, (&auto_upper, None, Some("fresh"), None), &table));
    assert!(blocks_in(&direct_job, (&home_nas.join("sub"), None, Some("fresh"), None), &table));

    // A job whose source lies beneath an autofs mount fails closed without probing beneath it.
    let mut deep_job = make_ops();
    push_job(
        &mut deep_job,
        3,
        "copy",
        State::Running,
        Some(copy_work(vec![auto_canon.join("sub/trap.txt")], dst, false)),
    );
    assert!(blocks_in(&deep_job, (&other, None, Some("fresh"), None), &table));
}

#[test]
fn compress_and_extract_protect_work_folders_beside_sources_and_in_workhome() {
    let d = TestDir::new("opscope-archive-work");
    let (src, out, wh, other) = (d.dir("src"), d.dir("out"), d.dir("workhome"), d.dir("other"));
    let (item, ssib) = (d.file("src/item.txt", "i"), d.file("src/sib.txt", "s"));
    let arc_file = d.file("other/bundle.zip", "z");

    // 1. Compress writing into a different folder stages .flea-work-arc-* beside the sources.
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "compress",
        State::Running,
        Some(archive_work(true, vec![s(&item)], PathBuf::new(), out.join("pack.zip"))),
    );
    {
        let _track = workhome::track_slot(Arc::clone(&ops.jobs.rows[0].work_dir));
        let work = workhome::work_for(&src, "arc", "archive", "pack.zip", || 1).unwrap();
        assert_eq!(work.dir.parent(), Some(src.as_path()));
        let work_leaf = work.dir.file_name().unwrap().to_string_lossy().into_owned();
        assert!(work_leaf.starts_with(".flea-work-arc-"));
        let work_sub = work.dir.join("inner");
        std::fs::create_dir(&work_sub).unwrap();

        assert!(blocks_rename(&ops, &s(&work.dir), "renamed_work"));
        assert!(blocks_newfile(&ops, &s(&work.dir), "extra.txt"));
        assert!(blocks_mkdir(&ops, &s(&work.dir), "sub", None));
        assert!(blocks_newfile(&ops, &s(&work_sub), "deep.txt"));
        assert!(blocks_rename(&ops, &s(&ssib), &work_leaf));

        // Unrelated siblings beside sources and unrelated folders stay allowed.
        assert!(!blocks_rename(&ops, &s(&ssib), "sib2.txt"));
        assert!(!blocks_mkdir(&ops, &s(&src), "fresh", None));
        assert!(!blocks_mkdir(&ops, &s(&other), "ok", None));
    }
    assert!(workhome::read_slot(&ops.jobs.rows[0].work_dir).is_none());

    // 2. Compress staged under workhome (copy-fallback mount) protects the chosen workhome folder.
    let _wh_guard = WorkHomeGuard;
    workhome::test_force_off_mount(Some(&src));
    workhome::test_local_roots(Some(vec![wh.clone()]));
    {
        let _track = workhome::track_slot(Arc::clone(&ops.jobs.rows[0].work_dir));
        let work = workhome::work_for(&src, "arc", "archive", "pack.zip", || 1).unwrap();
        assert_eq!(work.dir.parent(), Some(wh.as_path()));

        assert!(blocks_rename(&ops, &s(&work.dir), "renamed_wh"));
        assert!(blocks_newfile(&ops, &s(&work.dir), "extra.txt"));
        assert!(blocks_mkdir(&ops, &s(&work.dir), "sub", None));
        assert!(blocks_rename(&ops, &s(&wh), "wh2"));

        assert!(!blocks_mkdir(&ops, &s(&wh), "unrelated", None));
        assert!(!blocks_mkdir(&ops, &s(&other), "ok", None));
    }
    assert!(workhome::read_slot(&ops.jobs.rows[0].work_dir).is_none());

    // 3. Extract staged under workhome protects its .flea-work-ext-* folder too.
    workhome::test_force_off_mount(Some(&out));
    let mut ext_ops = make_ops();
    push_job(
        &mut ext_ops,
        2,
        "extract",
        State::Running,
        Some(archive_work(false, vec![], arc_file, out.join("bundle"))),
    );
    {
        let _track = workhome::track_slot(Arc::clone(&ext_ops.jobs.rows[0].work_dir));
        let work = workhome::work_for(&out, "ext", "archive", "bundle.zip", || 1).unwrap();
        assert_eq!(work.dir.parent(), Some(wh.as_path()));

        assert!(blocks_rename(&ext_ops, &s(&work.dir), "renamed_ext"));
        assert!(blocks_newfile(&ext_ops, &s(&work.dir), "extra.txt"));
        assert!(blocks_mkdir(&ext_ops, &s(&work.dir), "sub", None));

        assert!(!blocks_mkdir(&ext_ops, &s(&wh), "unrelated", None));
        assert!(!blocks_mkdir(&ext_ops, &s(&other), "ok", None));
    }
    assert!(workhome::read_slot(&ext_ops.jobs.rows[0].work_dir).is_none());
}

struct TrashRootGuard;

impl TrashRootGuard {
    fn set(path: PathBuf) -> Self {
        crate::backend::hometrash::set_test_trash_root(Some(path));
        Self
    }
}

impl Drop for TrashRootGuard {
    fn drop(&mut self) {
        crate::backend::hometrash::set_test_trash_root(None);
    }
}

fn transfer_with_policy(sources: Vec<PathBuf>, dest: PathBuf, moving: bool, ask_json: &str) -> crate::backend::jobwork::Work {
    let policy = crate::backend::collide::Ask::parse(ask_json).policy(None, &dest);
    let paths = sources.into_iter().map(|p| s(&p)).collect();
    crate::backend::jobwork::Work::Transfer {
        moving,
        paths,
        dest,
        selection: None,
        destination: None,
        policy,
    }
}

#[test]
fn replace_transfers_links_and_shelf_drops_protect_trash_folders() {
    let d = TestDir::new("opscope-replace-trash");
    let (_src, dst, other) = (d.dir("src"), d.dir("dst"), d.dir("other"));
    let src_file = d.file("src/a.txt", "a");
    let trash = d.dir("trash");
    let trash_files = d.dir("trash/files");
    let _trash_info = d.dir("trash/info");
    let old_item = d.file("trash/files/old.txt", "old");
    let _trash_guard = TrashRootGuard::set(trash.clone());

    // 1. Copy/move with Replace and Merge+Replace must protect Trash, Trash/files, and stored items.
    for (moving, ask) in [
        (false, r#"{"collide":"replace"}"#),
        (true, r#"{"collide":"replace"}"#),
        (false, r#"{"collide":"merge","inner":"replace"}"#),
    ] {
        let mut ops = make_ops();
        push_job(
            &mut ops,
            1,
            if moving { "move" } else { "copy" },
            State::Running,
            Some(transfer_with_policy(vec![src_file.clone()], dst.clone(), moving, ask)),
        );
        assert!(blocks_rename(&ops, &s(&trash), "trash2"), "{ask}: rename Trash");
        assert!(blocks_rename(&ops, &s(&trash_files), "files2"), "{ask}: rename Trash/files");
        assert!(blocks_rename(&ops, &s(&old_item), "old2.txt"), "{ask}: rename item in Trash/files");
        assert!(blocks_newfile(&ops, &s(&trash_files), "extra.txt"), "{ask}: newfile in Trash/files");
        assert!(blocks_mkdir(&ops, &s(&trash), "sub", None), "{ask}: mkdir in Trash");
        assert!(!blocks_mkdir(&ops, &s(&other), "ok", None), "{ask}: unrelated dir stays allowed");
    }

    // 2. Transfers that cannot replace (Keep, Merge+Keep) do not block Trash.
    for ask in [r#"{"collide":"keep"}"#, r#"{"collide":"merge","inner":"keep"}"#] {
        let mut ops = make_ops();
        push_job(
            &mut ops,
            2,
            "copy",
            State::Running,
            Some(transfer_with_policy(vec![src_file.clone()], dst.clone(), false, ask)),
        );
        assert!(!blocks_rename(&ops, &s(&old_item), "old2.txt"), "{ask}: Trash stays allowed");
        assert!(!blocks_mkdir(&ops, &s(&other), "ok", None));
    }

    // 3. Link and shelf transfers using transfer_scope protect Trash when Replace is active.
    let replace_pol = crate::backend::collide::Ask::parse(r#"{"collide":"replace"}"#).policy(None, &dst);
    assert!(replace_pol.can_replace());
    let mut live_rep = make_ops();
    let (id, _) = live_rep.claim_transfer();
    live_rep.live_scope = transfer_scope(vec![src_file.clone()], dst.clone(), replace_pol.can_replace()).map(|sc| (id, sc));
    assert!(blocks_rename(&live_rep, &s(&trash), "trash2"));
    assert!(blocks_rename(&live_rep, &s(&trash_files), "files2"));
    assert!(blocks_rename(&live_rep, &s(&old_item), "old2.txt"));
    assert!(blocks_newfile(&live_rep, &s(&trash_files), "extra.txt"));
    assert!(!blocks_mkdir(&live_rep, &s(&other), "ok", None));

    let keep_pol = crate::backend::collide::Ask::parse(r#"{"collide":"keep"}"#).policy(None, &dst);
    assert!(!keep_pol.can_replace());
    let mut live_keep = make_ops();
    let (id, _) = live_keep.claim_transfer();
    live_keep.live_scope = transfer_scope(vec![src_file.clone()], dst.clone(), keep_pol.can_replace()).map(|sc| (id, sc));
    assert!(!blocks_rename(&live_keep, &s(&old_item), "old2.txt"));

    // 4. Even when the home Trash root does not exist yet at transfer start, creating it or
    // touching items inside it once created is blocked for replacing live transfers.
    let lazy_trash = d.join("lazy_trash");
    let _lazy_guard = TrashRootGuard::set(lazy_trash.clone());
    let mut live_lazy = make_ops();
    let (id, _) = live_lazy.claim_transfer();
    live_lazy.live_scope = transfer_scope(vec![src_file], dst, true).map(|sc| (id, sc));
    assert!(blocks_mkdir(&live_lazy, &s(d.path()), "lazy_trash", None));
    std::fs::create_dir_all(lazy_trash.join("files")).unwrap();
    let lazy_old = d.file("lazy_trash/files/old.txt", "old");
    assert!(blocks_rename(&live_lazy, &s(&lazy_old), "old2.txt"));
    assert!(!blocks_mkdir(&live_lazy, &s(&other), "ok", None));
}
