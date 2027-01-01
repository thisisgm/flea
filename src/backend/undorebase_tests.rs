// Unit tests for path-qualified moved vs recreated identity rebasing across undo, redo, and copy lists.
use super::RebaseMap;
use crate::backend::collide::Policy;
use crate::backend::link::LinkKind;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::redo::Replay;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

fn id(ino: u64, kind: u32) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        kind,
        16,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        Some((1_700_000_000, 0)),
    )
}

fn reg(ino: u64) -> ItemIdentity {
    id(ino, 0o100000)
}

fn dir(ino: u64) -> ItemIdentity {
    id(ino, 0o040000)
}

fn link(ino: u64) -> ItemIdentity {
    id(ino, 0o120000)
}

#[test]
fn recreated_never_rewrites_undo_entries_and_rebases_matching_redo_paths_only() {
    let (old_dir, new_dir) = (dir(10), dir(11));
    let (old_link, new_link) = (link(20), link(21));
    let (old_src, new_src) = (reg(30), reg(31));
    let mut map = RebaseMap::split(
        std::iter::empty(),
        [
            (Path::new("/a/sub"), &old_dir, &new_dir),
            (Path::new("/a/one"), &old_link, &new_link),
            (Path::new("/a/src"), &old_src, &new_src),
        ],
    );
    assert!(!map.has_changes());
    assert!(!map.names_undo(old_link.parts()));
    assert!(map.names_redo(old_link.parts()));

    let mut undo_entry = Entry {
        op: "link".into(),
        steps: vec![
            Step::Linked {
                path: PathBuf::from("/a/one"),
                identity: old_link.clone(),
                source: PathBuf::from("/a/src"),
                kind: LinkKind::Absolute,
            },
            Step::Copied {
                from: PathBuf::from("/a/src"),
                to: PathBuf::from("/a/cp"),
                source: old_src.clone(),
                created: old_link.clone(),
                manifest: None,
                manifest_nonce: None,
                merge: false,
                rename_fat: false,
            },
        ],
    };
    let before_undo = undo_entry.clone();
    undo_entry.rebase_with(&mut |ident| map.moved(ident));
    assert_eq!(
        undo_entry, before_undo,
        "recreated pairs must never touch undo entries"
    );

    let mut replay = Replay::from_steps(
        "link".into(),
        vec![
            (
                Step::Linked {
                    path: PathBuf::from("/a/sub/two"),
                    identity: link(99),
                    source: PathBuf::from("/a/src"),
                    kind: LinkKind::Hard,
                },
                Some(old_src.clone()),
                Some((PathBuf::from("/a/sub"), old_dir.clone())),
                Some(old_dir.clone()),
            ),
            (
                Step::Linked {
                    path: PathBuf::from("/other/sub/two"),
                    identity: link(99),
                    source: PathBuf::from("/other/src"),
                    kind: LinkKind::Hard,
                },
                Some(old_src.clone()),
                Some((PathBuf::from("/other/sub"), old_dir.clone())),
                Some(old_dir.clone()),
            ),
        ],
    );
    assert!(replay.rebase_redo(&mut map).is_ok());
    let (_, steps) = replay.steps_data();
    assert_eq!(
        steps[0].1.as_ref(),
        Some(&new_src),
        "matching redo input follows recreated source"
    );
    assert_eq!(
        steps[0].2.as_ref().map(|(_, i)| i),
        Some(&new_dir),
        "matching redo parent follows recreated folder"
    );
    assert_eq!(
        steps[0].3.as_ref(),
        Some(&new_dir),
        "matching redo folder follows recreated folder"
    );
    assert_eq!(
        steps[1].1.as_ref(),
        Some(&old_src),
        "unrelated path input stays untouched"
    );
    assert_eq!(
        steps[1].2.as_ref().map(|(_, i)| i),
        Some(&old_dir),
        "unrelated path parent stays untouched"
    );
    assert_eq!(
        steps[1].3.as_ref(),
        Some(&old_dir),
        "unrelated path folder stays untouched"
    );
}

#[test]
fn recreated_same_batch_recycled_inode_never_chains() {
    let (old_a, new_a) = (reg(100), reg(200));
    let (old_b, new_b) = (reg(200), reg(300));
    assert_eq!(new_a, old_b, "new_a recycled old_b's exact identity");
    let map = RebaseMap::split(
        std::iter::empty(),
        [
            (Path::new("/a/one"), &old_a, &new_a),
            (Path::new("/a/two"), &old_b, &new_b),
        ],
    );

    let mut a = old_a.clone();
    map.redo_moved_at(Some(Path::new("/a/one")), &mut a);
    assert_eq!(
        a, new_a,
        "old_a must stop at new_a and not chain into old_b -> new_b"
    );

    let mut b = old_b.clone();
    map.redo_moved_at(Some(Path::new("/a/two")), &mut b);
    assert_eq!(b, new_b, "old_b maps directly to new_b at /a/two");

    let mut wrong_path = old_b.clone();
    map.redo_moved_at(Some(Path::new("/a/one")), &mut wrong_path);
    assert_eq!(
        wrong_path, old_b,
        "recreated /a/two must not rewrite /a/one"
    );

    let (old_da, new_da, new_db) = (dir(100), dir(200), dir(300));
    let dmap = RebaseMap::split(
        std::iter::empty(),
        [
            (Path::new("/a/dir"), &old_da, &new_da),
            (Path::new("/a/dir"), &new_da, &new_db),
        ],
    );
    let mut da = old_da.clone();
    dmap.redo_item_at(Some(Path::new("/a/dir")), &mut da);
    assert_eq!(
        da, new_da,
        "redo_item_at also stops after one recreated step"
    );
}

#[test]
fn moved_chains_while_recreated_and_moved_never_cross_chain() {
    let (a, b, c, d) = (reg(1), reg(2), reg(3), reg(4));
    let chain_map = RebaseMap::new([(&a, &b), (&b, &c)]);
    let mut x = a.clone();
    chain_map.moved(&mut x);
    assert_eq!(x, c, "moved changes still chain A -> B -> C");

    let mixed = RebaseMap::split(
        [(&a, &b)],
        [(Path::new("/a/one"), &b, &c), (Path::new("/a/one"), &d, &a)],
    );
    let mut m_redo = a.clone();
    mixed.redo_moved_at(Some(Path::new("/a/one")), &mut m_redo);
    assert_eq!(
        m_redo, b,
        "moved A -> B must not chain into recreated B -> C"
    );

    let mut r_redo = d.clone();
    mixed.redo_moved_at(Some(Path::new("/a/one")), &mut r_redo);
    assert_eq!(
        r_redo, a,
        "recreated D -> A must not chain into moved A -> B"
    );

    let mut r_undo = d.clone();
    mixed.moved(&mut r_undo);
    assert_eq!(r_undo, d, "recreated D -> A never touches undo");
}

#[test]
fn recreated_duplicate_old_resolves_to_final_identity() {
    let old = ItemIdentity::from_parts(7, 50, 0o100000, 16, (10, 0), (10, 0), Some((10, 0)));
    let mid = ItemIdentity::from_parts(7, 50, 0o100000, 16, (10, 0), (11, 0), Some((10, 0)));
    let last = ItemIdentity::from_parts(7, 50, 0o100000, 16, (10, 0), (12, 0), Some((10, 0)));
    let map = RebaseMap::split(
        std::iter::empty(),
        [
            (Path::new("/a/one"), &old, &mid),
            (Path::new("/a/one"), &old, &last),
        ],
    );
    let mut cur = old.clone();
    map.redo_moved_at(Some(Path::new("/a/one")), &mut cur);
    assert_eq!(
        cur, last,
        "duplicate recreated entries at one path resolve to the last ctime"
    );
}

#[test]
fn copy_list_recreated_is_path_qualified_across_separate_finishes() {
    let d = TestDir::new("undorebase-list");
    d.dir("src");
    d.dir("other");
    d.dir("dst");
    let mut paths: Vec<String> = (0..list::AT_LEAST - 1)
        .map(|n| {
            d.file(&format!("src/f{n:04}"), "x")
                .to_string_lossy()
                .into()
        })
        .collect();
    // Final entry comes from a different folder so the list carries both base/name and explicit trailing source bytes.
    let explicit = d.file("other/two", "y");
    paths.push(explicit.to_string_lossy().into());
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: None,
        collision: Policy::default(),
    };
    run_transfer_listed(
        1,
        false,
        paths,
        d.join("dst"),
        AtomicBool::new(false).into(),
        tx,
        checks,
        Some(d.join("history")),
    );
    let entry = rx
        .iter()
        .find_map(|msg| {
            if let OpMsg::TransferDone { entry, .. } = msg {
                Some(entry)
            } else {
                None
            }
        })
        .unwrap();
    let mut journal = Journal::new();
    journal.attach_test_shared(d.join("history"));
    journal.push(entry.clone());

    let list_step = entry
        .steps
        .iter()
        .find(|s| list::is_list(s))
        .expect("listed copy step");
    let mut reader = list::List::open(list_step).unwrap();
    let Step::Copied {
        from: one_path,
        source: one_src,
        created: one_created,
        ..
    } = reader.next().unwrap().unwrap()
    else {
        panic!("expected first copied step");
    };
    let mut last = None;
    while let Some(step) = reader.next().unwrap() {
        last = Some(step);
    }
    let Step::Copied {
        from: two_path,
        source: two_src,
        created: two_created,
        ..
    } = last.unwrap()
    else {
        panic!("expected last copied step");
    };
    assert_eq!(
        two_path, explicit,
        "trailing record preserves explicit source path"
    );

    // Finish 1: recreate one_path from one_src -> two_src (simulating inode reuse of two_src's old id) and also try to hit created.
    let (alt_created, final_created, new_two) = (reg(9003), reg(9004), reg(9005));
    list::moved_split(
        std::iter::empty(),
        [
            (one_path.as_path(), &one_created, &alt_created),
            (one_path.as_path(), &one_src, &two_src),
            (one_path.as_path(), &two_src, &new_two),
        ],
    );
    // Finish 2: recreate two_path from two_src -> new_two; one_path's source (now == two_src) must STAY two_src!
    list::moved_split(
        std::iter::empty(),
        [(two_path.as_path(), &two_src, &new_two)],
    );

    let mut reader = list::List::open(list_step).unwrap();
    let Step::Copied {
        source: after_one_src,
        created: after_one_created,
        ..
    } = reader.next().unwrap().unwrap()
    else {
        panic!("expected first copied step");
    };
    let mut after_last = None;
    while let Some(step) = reader.next().unwrap() {
        after_last = Some(step);
    }
    let Step::Copied {
        source: after_two_src,
        created: after_two_created,
        ..
    } = after_last.unwrap()
    else {
        panic!("expected last copied step");
    };
    assert_eq!(
        after_one_src, two_src,
        "finish 2 on two_path must not corrupt one_path's source"
    );
    assert_eq!(
        after_one_created, one_created,
        "recreated never rewrites one_path created slot"
    );
    assert_eq!(
        after_two_src, new_two,
        "finish 2 updates two_path explicit source to new_two"
    );
    assert_eq!(
        after_two_created, two_created,
        "recreated never rewrites two_path created slot"
    );

    // Moved changes still chain and update created slots.
    list::moved_split(
        [(&one_created, &alt_created), (&alt_created, &final_created)],
        std::iter::empty(),
    );
    let Step::Copied {
        created: moved_created,
        ..
    } = list::List::open(list_step)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
    else {
        panic!("expected copied step");
    };
    assert_eq!(
        moved_created, final_created,
        "moved changes chain and update list created slot"
    );
}
