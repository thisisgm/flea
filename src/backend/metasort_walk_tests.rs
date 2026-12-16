use super::*;

#[test]
fn folders_order_by_walked_size_with_name_order_reversed() {
    let d = TestDir::new("sizerev");
    d.dir("zz");
    d.dir("aa");
    d.file("aa/big", &"x".repeat(300));
    let mut l = Listing::new();
    l.push("zz", true);
    l.push("aa", true);
    sort_by_stat(&mut l, d.path(), SortBy::Size, false, false);
    assert_eq!(names(&l), "zz aa", "name order alone answers aa zz");
    sort_by_stat(&mut l, d.path(), SortBy::Size, true, false);
    assert_eq!(names(&l), "aa zz");
}

#[test]
fn a_folder_counts_its_whole_subtree_not_its_entry_count() {
    let d = TestDir::new("sizesub");
    d.dir("one");
    d.file("one/big", &"x".repeat(500));
    d.dir("many");
    for i in 0..10 {
        d.file(&format!("many/f{}", i), "0123456789");
    }
    let mut l = Listing::new();
    l.push("many", true);
    l.push("one", true);
    sort_by_stat(&mut l, d.path(), SortBy::Size, false, false);
    assert_eq!(
        names(&l),
        "many one",
        "ten small files still total less than one large file"
    );
    sort_by_stat(&mut l, d.path(), SortBy::Size, true, false);
    assert_eq!(names(&l), "one many");
}

#[test]
fn equal_walked_sizes_fall_back_to_name_order_stably() {
    let d = TestDir::new("sizedirtie");
    d.dir("b");
    d.dir("a");
    let mut once = Listing::new();
    let mut again = Listing::new();
    for n in ["b", "a"] {
        once.push(n, true);
    }
    for n in ["a", "b"] {
        again.push(n, true);
    }
    sort_by_stat(&mut once, d.path(), SortBy::Size, false, false);
    sort_by_stat(&mut again, d.path(), SortBy::Size, false, false);
    assert_eq!(
        names(&once),
        "a b",
        "the tie-break is the name order, digits by value"
    );
    assert_eq!(names(&once), names(&again), "whatever readdir said");
}

#[test]
fn an_unreadable_folder_sorts_by_what_was_counted() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let d = TestDir::new("sizelocked");
    d.dir("big");
    d.file("big/payload", &"x".repeat(1000));
    d.dir("locked");
    d.file("locked/secret", "tiny");
    std::fs::set_permissions(d.join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(d.join("locked")).is_ok() {
        // Root bypasses the mode, so this fixture cannot deny anything here.
        std::fs::set_permissions(d.join("locked"), std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let mut l = Listing::new();
    l.push("locked", true);
    l.push("big", true);
    let walked = walk_all(d.path(), &l, Instant::now() + Duration::from_secs(60));
    sort_by_stat(&mut l, d.path(), SortBy::Size, true, false);
    let ordered = names(&l);
    std::fs::set_permissions(d.join("locked"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let locked = walked[0].expect("a locked directory is a floor, never an unknown");
    assert!(locked.partial, "the unreadable row carries partial");
    let big = walked[1].expect("a readable directory carries its walked size");
    assert!(!big.partial, "the readable row carries no partial");
    assert_eq!(
        ordered, "big locked",
        "a floor still orders, below what counted more"
    );
}

#[test]
fn walk_all_answers_some_for_directories_and_none_for_files() {
    use std::time::{Duration, Instant};
    let d = TestDir::new("walkallshape");
    d.dir("sub");
    d.file("sub/inner", "x");
    d.file("top", "yyy");
    let mut l = Listing::new();
    l.push("sub", true);
    l.push("top", false);
    l.push("gone-dir", true);
    let walked = walk_all(d.path(), &l, Instant::now() + Duration::from_secs(60));
    assert_eq!(walked.len(), 3);
    assert!(
        walked[0].is_some(),
        "a directory row carries its walked size"
    );
    assert!(
        walked[1].is_none(),
        "a file row carries nothing to sort a folder by"
    );
    let missing = walked[2].expect("a vanished directory is a floor, never an unknown");
    assert!(
        missing.partial,
        "nothing was counted past the missing entry itself"
    );
}

#[test]
fn an_exhausted_budget_floors_every_folder() {
    use std::time::{Duration, Instant};
    let d = TestDir::new("sizebudget");
    d.dir("one");
    d.file("one/big", &"x".repeat(500));
    d.dir("two");
    d.file("two/big", &"x".repeat(500));
    let mut l = Listing::new();
    l.push("one", true);
    l.push("two", true);
    let walked = walk_all(d.path(), &l, Instant::now() - Duration::from_secs(1));
    assert_eq!(walked.len(), 2);
    for (i, w) in walked.iter().enumerate() {
        let w = w.expect("an over-budget folder is a floor, never an unknown");
        assert!(
            w.partial,
            "row {} carries partial under an exhausted budget",
            i
        );
    }
    let full = crate::backend::dirsize::walk(&d.join("one"));
    assert!(
        !full.partial,
        "the full walk sets the total this floors against"
    );
    assert!(
        walked[0].unwrap().bytes < full.bytes,
        "the floor counts less than the subtree total"
    );
    let full = crate::backend::dirsize::walk(&d.join("two"));
    assert!(
        walked[1].unwrap().bytes < full.bytes,
        "the second floor too"
    );
}

// The listing sorted by a walk whose deadline had already passed, the order a share must keep.
fn expired_order(d: &TestDir, l: &mut Listing) -> String {
    let walked = walk_all(d.path(), l, Instant::now() - Duration::from_secs(1));
    let mut rows: Vec<usize> = (0..l.len()).filter(|&i| l.is_dir(i)).collect();
    rows.sort_by_key(|&i| {
        (
            walked[i].map_or(0, |size| size.bytes),
            l.name(i).to_string(),
        )
    });
    rows.iter()
        .map(|&i| l.name(i))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_size_sort_on_a_share_walks_no_folder_and_keeps_the_expired_order() {
    let (d, mut l) = tree("sizenet");
    let expired = expired_order(&d, &mut l);
    let (_, _, seed) = sort_by_stat_as(
        &mut l,
        d.path(),
        "network",
        SortBy::Size,
        false,
        false,
        &Known::new(),
    );
    let folders: Vec<_> = seed.iter().flatten().map(|result| result.size).collect();
    assert_eq!(folders.len(), 2, "both folders carry an answer");
    assert!(
        folders.iter().all(|f| f.partial),
        "a refused walk answers a floor, never a total"
    );
    let own = std::fs::symlink_metadata(d.join("1")).unwrap().len();
    // "1" holds a 512-byte file, so a walk would count it; the floor is the folder entry alone.
    assert!(
        folders.iter().any(|f| f.bytes == own),
        "the floor is the entry size, not the subtree"
    );
    assert_eq!(
        names(&l)
            .split(' ')
            .filter(|n| *n == "1" || *n == "11")
            .collect::<Vec<_>>()
            .join(" "),
        expired
    );
}

#[test]
fn a_phone_is_refused_like_a_share_and_a_local_class_still_walks() {
    for class in ["network", "phone"] {
        let (d, mut l) = tree("sizephone");
        let (_, _, seed) = sort_by_stat_as(
            &mut l,
            d.path(),
            class,
            SortBy::Size,
            false,
            false,
            &Known::new(),
        );
        assert!(
            seed.iter().flatten().all(|f| f.size.partial),
            "{} walks nothing",
            class
        );
    }
    for class in ["", "usb"] {
        let (d, mut l) = tree("sizelocal");
        let (_, _, seed) = sort_by_stat_as(
            &mut l,
            d.path(),
            class,
            SortBy::Size,
            false,
            false,
            &Known::new(),
        );
        assert!(
            seed.iter().flatten().all(|f| !f.size.partial),
            "class {:?} still walks",
            class
        );
        assert_eq!(names(&l), "11 1 3 2", "and orders by the walked size");
    }
}
