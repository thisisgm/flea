use super::*;
use crate::backend::{
    scan::scan,
    sort::{sort_listing, SortBy},
    testdir::TestDir,
};

fn sized(root: &TestDir, name: &str, bytes: usize) {
    root.file(name, &"x".repeat(bytes));
}

fn listed(root: &TestDir) -> Listing {
    scan(root.path().to_str().unwrap(), false).unwrap().0
}

fn by_size(l: &mut Listing, root: &TestDir, desc: bool) -> Vec<String> {
    let known = Default::default();
    sort_listing(l, root.path(), SortBy::Size, desc, false, &known);
    (0..l.len()).map(|row| l.name(row).to_owned()).collect()
}

fn held(l: &Listing) -> Option<*const SortStats> {
    l.sort_stats.as_ref().map(Arc::as_ptr)
}

#[test]
fn a_new_direction_and_a_return_read_the_held_figures() {
    let root = TestDir::new("sort-stats");
    for (name, bytes) in [("a", 3), ("b", 1), ("c", 2)] {
        sized(&root, name, bytes);
    }
    let mut l = listed(&root);
    assert_eq!(by_size(&mut l, &root, false), ["b", "c", "a"]);
    let first = held(&l);
    assert!(first.is_some(), "a local scan keeps its figures");
    assert_eq!(by_size(&mut l, &root, true), ["a", "c", "b"]);
    sort_listing(
        &mut l,
        root.path(),
        SortBy::Name,
        false,
        false,
        &Default::default(),
    );
    assert_eq!(by_size(&mut l, &root, true), ["a", "c", "b"]);
    assert_eq!(held(&l), first, "no pass ran again");
}

#[test]
fn a_write_in_the_folder_ends_the_held_figures() {
    let root = TestDir::new("sort-stats-write");
    for (name, bytes) in [("a", 3), ("b", 1)] {
        sized(&root, name, bytes);
    }
    let mut l = listed(&root);
    assert_eq!(by_size(&mut l, &root, false), ["b", "a"]);
    sized(&root, "b", 9);
    assert_eq!(by_size(&mut l, &root, false), ["a", "b"]);
}

#[test]
fn old_figures_and_a_folder_moved_away_are_read_again() {
    let root = TestDir::new("sort-stats-age");
    sized(&root, "a", 3);
    let mut l = listed(&root);
    stats_for(root.path(), &mut l);
    let held = l.sort_stats.take().unwrap();
    assert!(held.answer(root.path(), &l).is_some());
    assert!(held.answer(Path::new("/"), &l).is_none());
    let mut old = Arc::try_unwrap(held).unwrap();
    old.at = Instant::now().checked_sub(HELD_FOR).unwrap();
    assert!(old.answer(root.path(), &l).is_none());
}

#[test]
fn a_child_write_moves_its_folder_even_from_held_figures() {
    let root = TestDir::new("sort-stats-folder");
    let folder = root.dir("folder");
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000);
    std::fs::File::open(&folder)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let mut l = listed(&root);
    let (before, _) = stats_for(root.path(), &mut l);
    let first = held(&l);
    std::fs::write(folder.join("child"), "x").unwrap();
    let (after, _) = stats_for(root.path(), &mut l);
    assert_eq!(held(&l), first, "the parent's watch saw nothing");
    assert_eq!(before[0].mtime, 1_000);
    assert!(after[0].mtime > before[0].mtime);
}

// Sample input: sorted/a and elsewhere/link are one file, so a write through the link moves no watch on sorted.
#[test]
fn a_write_through_another_folders_hard_link_reaches_the_next_sort() {
    let root = TestDir::new("sort-stats-link");
    let (sorted, elsewhere) = (root.dir("sorted"), root.dir("elsewhere"));
    std::fs::write(sorted.join("a"), "x").unwrap();
    std::fs::write(sorted.join("b"), "xx").unwrap();
    let link = elsewhere.join("link");
    std::fs::hard_link(sorted.join("a"), &link).unwrap();
    let mut l = scan(sorted.to_str().unwrap(), false).unwrap().0;
    let order = |l: &mut Listing, by, desc| {
        sort_listing(l, &sorted, by, desc, false, &Default::default());
        [0, 1].map(|row| l.name(row).to_owned())
    };
    assert_eq!(order(&mut l, SortBy::Size, false), ["a", "b"]);
    let first = held(&l);
    assert!(first.is_some());
    std::fs::write(&link, "x".repeat(9)).unwrap();
    assert_eq!(order(&mut l, SortBy::Size, true), ["a", "b"]);
    assert_eq!(order(&mut l, SortBy::Size, false), ["b", "a"]);
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000);
    let file = std::fs::File::options().write(true).open(&link).unwrap();
    file.set_modified(old).unwrap();
    assert_eq!(order(&mut l, SortBy::Mtime, false), ["a", "b"]);
    assert_eq!(held(&l), first, "the folder's watch saw none of it");
}

#[test]
fn a_watched_flat_folder_refreshes_a_network_file_mount() {
    let root = TestDir::new("sort-stats-file-mount");
    let sorted = root.dir("sorted");
    let mount = sorted.join("mounted");
    let alias = root.path().join("server-write");
    std::fs::write(&mount, "x").unwrap();
    std::fs::write(sorted.join("local"), "xxx").unwrap();
    // The alias simulates a write from the server without an event in the watched folder.
    std::fs::hard_link(&mount, &alias).unwrap();
    let _body = iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:9 /remote {} rw - nfs4 host:/ rw\n",
        mount.display()
    ));
    let mut l = scan(sorted.to_str().unwrap(), false).unwrap().0;
    let order = |l: &mut Listing| {
        sort_listing(l, &sorted, SortBy::Size, false, false, &Default::default());
        [0, 1].map(|row| l.name(row).to_owned())
    };
    assert_eq!(order(&mut l), ["mounted", "local"]);
    let held = Arc::clone(l.sort_stats.as_ref().unwrap());
    assert!(held.watched() && held.linked.is_empty());
    assert_eq!(folders(&l), 0);
    std::fs::write(&alias, "xxxxxxxxx").unwrap();
    assert!(matches!(&held.guard, Guard::Watched(watch) if watch.unchanged(&sorted)));
    assert_eq!(order(&mut l), ["local", "mounted"]);
    assert!(Arc::ptr_eq(l.sort_stats.as_ref().unwrap(), &held));
}

#[test]
fn ordered_arena_uses_the_sequential_iterator() {
    let mut l = Listing::new();
    for n in 0..4 {
        let order = arena_order(&l);
        assert!(matches!(order, ArenaOrder::Sequential(_)));
        assert!(order.eq(0..n));
        l.push("entry", false);
    }
}

#[test]
fn unordered_arena_preserves_equal_offsets_in_packed_and_radix_orders() {
    // Only offsets are used here. Exercise both sides of each radix boundary with repeated offsets.
    for (n, max_off) in [
        (17, 12),
        (2048, 2047),
        (2048, 2048),
        (2048, 4_194_303),
        (2048, 4_194_304),
        (2048, u32::MAX),
    ] {
        let mut l = Listing::with_reserve(n, n);
        for row in 0..n {
            l.push("x", false);
            l.spans[row].off = [max_off, 0, max_off / 2, 1][row % 4];
        }
        let mut expected: Vec<_> = (0..n).collect();
        expected.sort_by_key(|&row| l.spans[row].off);
        let order = arena_order(&l);
        assert!(if n < 2048 {
            matches!(order, ArenaOrder::Packed(_))
        } else {
            matches!(order, ArenaOrder::Pairs(_))
        });
        assert!(order.eq(expected), "n={n}, max_off={max_off}");
    }
}

#[test]
fn a_listing_with_too_many_rows_to_read_again_holds_nothing() {
    let root = TestDir::new("sort-stats-folders");
    for n in 0..=REREAD_LIMIT {
        root.dir(&format!("folder-{n}"));
    }
    let mut l = listed(&root);
    assert!(!watchable(root.path(), &l), "no watch is armed for it");
    stats_for(root.path(), &mut l);
    assert!(l.sort_stats.is_none());

    let root = TestDir::new("sort-stats-links");
    sized(&root, "file", 1);
    for n in 0..REREAD_LIMIT {
        std::fs::hard_link(root.path().join("file"), root.path().join(format!("{n}"))).unwrap();
    }
    let mut l = listed(&root);
    let (stats, _) = stats_for(root.path(), &mut l);
    assert!(l.sort_stats.is_none());
    assert!(stats.iter().all(|stat| stat.size == 1));
    std::fs::remove_file(root.path().join("0")).unwrap();
    let mut l = listed(&root);
    stats_for(root.path(), &mut l);
    assert_eq!(
        l.sort_stats.as_ref().unwrap().linked.len(),
        REREAD_LIMIT,
        "the limit itself is kept"
    );
}

#[test]
fn a_share_holds_unwatched_figures_for_flips_and_a_set_of_paths_holds_nothing() {
    let root = TestDir::new("sort-stats-share");
    let shared = root.dir("shared");
    std::fs::write(shared.join("a"), "xxx").unwrap();
    std::fs::write(shared.join("b"), "x").unwrap();
    std::fs::write(shared.join("c"), "xx").unwrap();
    let link = root.path().join("link");
    std::os::unix::fs::symlink(&shared, &link).unwrap();
    for (kind, watched) in [
        ("nfs4", false),
        ("cifs", false),
        ("fuse.sshfs", false),
        ("virtiofs", false),
        ("vboxsf", false),
        ("lustre", false),
        ("ext4", true),
    ] {
        let body = format!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:9 / {} rw - {kind} host rw\n",
            shared.display()
        );
        let _mounted = iomount::test_hold_body(body);
        for path in [&shared, &link] {
            let mut l = scan(path.to_str().unwrap(), false).unwrap().0;
            let w = statx::calls::watch(&shared);
            let known = Default::default();
            sort_listing(&mut l, path, SortBy::Size, false, false, &known);
            let first = held(&l);
            assert!(first.is_some(), "{kind} {}", path.display());
            assert_eq!(
                matches!(l.sort_stats.as_ref().unwrap().guard, Guard::Watched(_)),
                watched,
                "{kind} {}",
                path.display()
            );
            assert_eq!(
                l.guarded(),
                watched,
                "{kind}: only a watch holds a descriptor to close"
            );
            let after_first = w.for_name("a").len();
            assert!(after_first > 0, "{kind}: first sort reads attributes");
            // Flipping direction and switching to mtime must not stat again.
            sort_listing(&mut l, path, SortBy::Size, true, false, &known);
            assert_eq!(
                (0..l.len()).map(|r| l.name(r)).collect::<Vec<_>>(),
                ["a", "c", "b"]
            );
            sort_listing(&mut l, path, SortBy::Mtime, false, false, &known);
            assert_eq!(held(&l), first, "{kind}: held figures reused");
            assert_eq!(
                w.for_name("a").len(),
                after_first,
                "{kind} {}: flip and column switch must make zero extra attribute reads",
                path.display()
            );
        }
    }
    // Unwatched figures expire after UNWATCHED_HELD_FOR, miss on another path, and drop on refresh.
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:9 / {} rw - nfs4 host rw\n",
        shared.display()
    );
    let _mounted = iomount::test_hold_body(body);
    let mut l = scan(shared.to_str().unwrap(), false).unwrap().0;
    stats_for(&shared, &mut l);
    let held_stats = l.sort_stats.take().unwrap();
    assert!(held_stats.answer(&shared, &l).is_some());
    assert!(held_stats.answer(Path::new("/"), &l).is_none());
    let mut old = Arc::try_unwrap(held_stats).unwrap();
    old.at = Instant::now().checked_sub(UNWATCHED_HELD_FOR).unwrap();
    assert!(old.answer(&shared, &l).is_none());

    // A stopped Pace does not cache partial figures.
    let pace = iomount::Pace::test_stoppable();
    pace.stop_for_test();
    let mut stopped_l = scan(shared.to_str().unwrap(), false).unwrap().0;
    crate::backend::meta::with_pace(&pace, || stats_for(&shared, &mut stopped_l));
    assert!(stopped_l.sort_stats.is_none());

    // Refresh (a fresh Listing) reads again and observes server-side changes.
    std::fs::write(shared.join("b"), "xxxxxxxxx").unwrap();
    let mut refreshed = scan(shared.to_str().unwrap(), false).unwrap().0;
    let w = statx::calls::watch(&shared);
    sort_listing(
        &mut refreshed,
        &shared,
        SortBy::Size,
        true,
        false,
        &Default::default(),
    );
    assert!(!w.for_name("b").is_empty(), "refresh must read again");
    assert_eq!(refreshed.name(0), "b", "refresh must sort by new size");

    // A set of paths (no base_ino) still holds nothing.
    let mut paths = Listing::new();
    paths.push("a", false);
    stats_for(&shared, &mut paths);
    assert!(paths.sort_stats.is_none());
}
