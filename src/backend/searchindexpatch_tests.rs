use super::*;
use crate::backend::searchwatch::Watch;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

#[test]
fn search_a_subtree_gone_before_its_read_is_not_unreadable() {
    for watched in [false, true] {
        for replacement in ["absent", "file", "symlink"] {
            let d = TestDir::new("subtreegone");
            let target = TestDir::new("subtreegone-target");
            if replacement == "file" {
                d.file("gone", "");
            }
            if replacement == "symlink" {
                std::os::unix::fs::symlink(target.path(), d.join("gone")).unwrap();
            }
            let (events, _receiver) = crate::backend::events::channel();
            let watch = watched.then(|| Watch::new(d.path(), false, events));
            let core = watch.as_ref().map(|watch| watch.core.as_ref());
            if let Some(core) = core {
                assert!(
                    core.arm_local(Path::new("gone"), ""),
                    "a vanished descendant is not a registration failure"
                );
                assert!(
                    !core.drain().failed,
                    "the real watch has not reported a failure"
                );
            }
            let mut index = Index::new();
            assert!(index.push("gone", true));
            index.fill_subtrees(d.path(), &[b"gone".to_vec()], false, "", core);
            assert_eq!(
                index.partial, None,
                "a vanished or replaced local directory is not unreadable"
            );
            assert_eq!(index.len(), 1, "the parent patch owns the discovered row");
            assert!(index.patch_watched(d.path(), Path::new(""), false, "", core));
            assert_eq!(index.len(), usize::from(replacement != "absent"));
            if index.len() != 0 {
                assert!(!index.is_dir(0), "the parent reconciles the new kind");
            }
            assert_eq!(index.partial, None);
            if let Some(core) = core {
                core.drain();
                if replacement == "file" {
                    std::fs::write(d.join("gone"), "x").unwrap();
                }
                if replacement == "symlink" {
                    target.file("probe", "");
                }
                d.file("probe", "");
                core.flush();
                let dirs = core.drain().dirs;
                assert_eq!(
                    dirs,
                    [std::path::PathBuf::new()].into(),
                    "{replacement}: no watch was registered on gone, so events stay the root's"
                );
            }
        }
    }
}

#[test]
fn search_a_missing_scope_or_remote_subtree_stays_unreadable() {
    let d = TestDir::new("subtreerefused");
    let mut index = Index::new();
    index.fill_subtrees(&d.join("absent"), &[Vec::new()], false, "", None);
    assert_eq!(
        index.partial,
        Some("unreadable"),
        "a vanished scope is still a failed read"
    );
    let body = format!("1 0 0:1 / {} rw - nfs server:/ rw\n", d.path().display());
    let mut index = Index::new();
    index.fill_subtrees(d.path(), &[b"gone".to_vec()], false, &body, None);
    assert_eq!(
        index.partial,
        Some("unreadable"),
        "a remote snapshot has no parent watch to reconcile it"
    );
    let mut index = Index::new();
    index.fill_subtrees(d.path(), &[b"invalid\0name".to_vec()], false, "", None);
    assert_eq!(
        index.partial,
        Some("unreadable"),
        "other read failures are still reported"
    );
}

#[test]
fn search_a_permission_denied_local_subtree_stays_partial() {
    for watched in [false, true] {
        let d = TestDir::new("subtree-permission-denied");
        let denied = d.dir("denied");
        d.file("denied/needle", "");
        assert!(d.join(".flea-test-sandbox").is_file());
        d.assert_contains(&denied);
        std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_dir(&denied).is_ok() {
            eprintln!("skipped: this process overrides directory permissions, so mode 000 cannot produce EACCES");
            return;
        }
        let error = crate::backend::searchread::read(&denied)
            .err()
            .expect("chmod 000 must refuse the real directory read");
        assert_eq!(
            error.raw_os_error(),
            Some(13),
            "this fixture must exercise EACCES"
        );
        assert!(
            read_bounded(&denied, "", false, false).is_err(),
            "EACCES must not become a vanished directory"
        );
        let (events, _receiver) = crate::backend::events::channel();
        let watch = watched.then(|| Watch::new(d.path(), false, events));
        let core = watch.as_ref().map(|watch| watch.core.as_ref());
        let mut index = Index::new();
        assert!(index.push("denied", true));
        index.fill_subtrees(d.path(), &[b"denied".to_vec()], false, "", core);
        let reason = if watched {
            "watch_failed"
        } else {
            "unreadable"
        };
        assert_eq!(
            index.partial,
            Some(reason),
            "the first real failure stays reported"
        );
        assert_eq!(
            index.len(),
            1,
            "the unreadable subtree's descendants were not invented"
        );
        d.assert_contains(&denied);
    }
}

#[test]
fn search_patch_allocation_refusal_child() {
    let Ok(case) = std::env::var("FLEA_SEARCH_PATCH_ALLOC_CASE") else {
        return;
    };
    use crate::backend::searchprior::alloc_tests::{
        count_allocations, refuse_allocations_after as refuse_after,
    };
    let check_invariants = super::super::compact_tests::assert_span_invariants;
    match case.as_str() {
        "drop_block_subtree" => {
            let mut index = Index::new();
            assert!(index.push("keep", true));
            assert!(index.push("keep/stay.txt", false));
            assert!(index.push("tree", true));
            assert!(index.push("tree/top.txt", false));
            for i in 0..16u32 {
                assert!(index.push(format!("tree/c{i:02}"), true));
                assert!(index.push(format!("tree/c{i:02}/f.txt"), false));
            }
            for j in 0..16u32 {
                assert!(index.push(format!("tree/c00/g{j:02}"), true));
                assert!(index.push(format!("tree/c00/g{j:02}/leaf.txt"), false));
            }
            let tree_name = index.names.intern(b"tree").unwrap();
            let tree_dir = index
                .blocks
                .directory(&index.names, EMPTY, tree_name)
                .unwrap();
            let before: Vec<(Vec<u8>, bool)> = (0..index.len())
                .map(|row| (index.raw(row), index.is_dir(row)))
                .collect();
            // Refuse at seed (0), depth-1 child gather (1), and depth-2 grandchild gather (2).
            for allow in [0usize, 1, 2] {
                let result = refuse_after(allow, || index.drop_block(tree_dir));
                assert_eq!(
                    result,
                    Err("allocation"),
                    "allow={allow} must refuse cleanly"
                );
                assert_eq!(
                    index.len(),
                    before.len(),
                    "allow={allow} must mutate no rows"
                );
                let after: Vec<(Vec<u8>, bool)> = (0..index.len())
                    .map(|row| (index.raw(row), index.is_dir(row)))
                    .collect();
                assert_eq!(after, before, "allow={allow} must preserve every row");
                check_invariants(&index);
            }
            index.drop_block(tree_dir).unwrap();
            assert_eq!(index.blocks.first_row(tree_dir), None);
            assert_eq!(index.len(), 3);
            check_invariants(&index);
        }
        "reset_tree_mid_drop_abort" => {
            let d = TestDir::new("reset-tree-mid-abort");
            let mut index = Index::new();
            for (path, is_dir) in [
                ("d0", true),
                ("d1", true),
                ("d0/a.txt", false),
                ("d0/b.txt", false),
                ("d1/x.txt", false),
                ("d1/y.txt", false),
                ("d0/c.txt", false),
            ] {
                assert!(index.push(path, is_dir));
            }
            assert_eq!(index.len(), 7);
            assert_eq!(index.partial, None);
            // Allow the directory seed and first move; refuse the second swap's extra-span reservation.
            let changed = refuse_after(2, || {
                index.reset_tree(d.path(), Path::new("d0"), false, "", None)
            });
            assert!(changed, "abort_patch returns true after partial progress");
            assert_eq!(index.partial, Some("allocation"));
            assert_eq!(index.len(), 6, "one row removed before second swap refused");
            assert_eq!(
                index.last_patch(),
                (&[(2usize, 6usize)][..], 6usize),
                "abort_patch must update survivors to rows.len() and keep applied move"
            );
            check_invariants(&index);
        }
        "reset_tree_gather_abort" => {
            let d = TestDir::new("reset-tree-gather-abort");
            let mut index = Index::new();
            assert!(index.push("root", true));
            for i in 0..16u32 {
                assert!(index.push(format!("root/c{i:02}"), true));
                assert!(index.push(format!("root/c{i:02}/f.txt"), false));
            }
            let before = index.len();
            let changed = refuse_after(1, || {
                index.reset_tree(d.path(), Path::new("root"), false, "", None)
            });
            assert!(changed, "abort_patch returns true on gather refusal");
            assert_eq!(index.partial, Some("allocation"));
            assert_eq!(index.len(), before, "gather refusal must touch zero rows");
            assert_eq!(index.last_patch(), (&[][..], before));
            check_invariants(&index);
        }
        "patch_dir_snapshot_abort" => {
            let d = TestDir::new("patch-dir-snapshot-abort");
            d.dir("changed");
            let rel = Path::new("changed");
            let mut index = Index::new();
            for (path, is_dir) in [
                ("changed", true),
                ("changed/a.txt", false),
                ("keep.txt", false),
                ("changed/b.txt", false),
            ] {
                assert!(index.push(path, is_dir));
            }
            let parent = index.parent(b"changed").unwrap();
            let snapshot = |index: &Index| {
                let rows: Vec<_> = index
                    .rows
                    .iter()
                    .map(|row| (row.name, row.parent(), row.flags().0))
                    .collect();
                let spans: Vec<_> = std::iter::once(EMPTY)
                    .chain(0..index.blocks.len() as u32)
                    .map(|dir| index.blocks.dir_spans_desc(dir).unwrap())
                    .collect();
                (rows, spans)
            };
            assert_eq!(
                index.blocks.dir_spans_desc(parent).unwrap(),
                [(3, 4), (1, 2)]
            );
            let before = snapshot(&index);
            // Warm one-time process caches (such as GVFS root discovery) before counting steady-state read allocations.
            let _ = read_bounded(&d.path().join(rel), "", false, false);
            let (listing, read_allocs) =
                count_allocations(|| read_bounded(&d.path().join(rel), "", false, false));
            let listing = listing.unwrap().unwrap();
            assert_eq!(listing.len(), 0);
            assert_eq!(listing.partial, None);
            // Allow only the path join and read; the first reconciliation allocation is the snapshot.
            let changed = refuse_after(read_allocs, || index.patch_dir(d.path(), rel, false, ""));
            assert!(changed);
            assert_eq!(index.partial, Some("allocation"));
            assert_eq!(snapshot(&index), before);
            assert_eq!(index.last_patch(), (&[][..], index.rows.len()));
            check_invariants(&index);
            assert_eq!(
                refuse_after(0, || index.blocks.dir_spans_desc(parent)),
                Err("allocation")
            );
        }
        "patch_dir_mid_remove_abort" => {
            let d = TestDir::new("patch-dir-mid-remove-abort");
            d.dir("changed");
            let rel = Path::new("changed");
            let mut index = Index::new();
            for (path, is_dir) in [
                ("changed", true),
                ("changed/a.txt", false),
                ("keep", true),
                ("keep/x.txt", false),
                ("keep/y.txt", false),
                ("changed/b.txt", false),
            ] {
                assert!(index.push(path, is_dir));
            }
            let _ = read_bounded(&d.path().join(rel), "", false, false);
            let (listing, read_allocs) =
                count_allocations(|| read_bounded(&d.path().join(rel), "", false, false));
            let listing = listing.unwrap().unwrap();
            assert_eq!(listing.len(), 0);
            assert_eq!(listing.partial, None);
            // Allow the read, span snapshot, and first move; refuse the cross-parent swap's extra span.
            let changed = refuse_after(read_allocs + 2, || {
                index.patch_dir(d.path(), rel, false, "")
            });
            assert!(changed, "abort_patch returns true after partial progress");
            assert_eq!(index.partial, Some("allocation"));
            assert_eq!(index.len(), 5, "only the tail row was removed");
            assert_eq!(index.last_patch(), (&[(5usize, 5usize)][..], index.len()));
            check_invariants(&index);
        }
        other => panic!("unknown patch allocation case: {other}"),
    }
}

#[test]
fn search_drop_block_and_reset_tree_report_allocation_refusal() {
    for case in [
        "drop_block_subtree",
        "reset_tree_mid_drop_abort",
        "reset_tree_gather_abort",
        "patch_dir_snapshot_abort",
        "patch_dir_mid_remove_abort",
    ] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "backend::searchindex::patch::tests::search_patch_allocation_refusal_child",
                "--nocapture",
            ])
            .env("FLEA_SEARCH_PATCH_ALLOC_CASE", case)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        eprintln!(
            "case={case} status={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{case} must run and return allocation refusal instead of aborting; stdout={stdout}"
        );
    }
}
