use super::*;
use crate::backend::testdir::TestDir;
use std::sync::{Condvar, Mutex};

#[test]
fn a_known_size_survives_an_expired_sort_budget() {
    let dir = TestDir::new("size-sort-known");
    let path = dir.dir("known");
    dir.dir("unknown");
    let mut listing = Listing::new();
    listing.push("unknown", true);
    listing.push("known", true);
    let known = Known::from([(
        path,
        DirSize {
            bytes: 73,
            partial: false,
        },
    )]);
    let result = walk_all_known(dir.path(), &listing, Instant::now(), &known);
    let unknown = result[0].unwrap();
    let cached = result[1].unwrap();
    assert!(unknown.size.partial && unknown.cached.is_none());
    assert_eq!(cached.size.bytes, 73);
    assert!(!cached.size.partial && cached.cached.is_some());
}

#[test]
fn an_idle_worker_takes_the_small_sibling_behind_a_slow_walk() {
    let dir = TestDir::new("size-sort-work");
    let mut listing = Listing::new();
    for name in ["slow", "small", "other", "last"] {
        listing.push(name, true);
    }
    let started = Mutex::new(false);
    let changed = Condvar::new();
    let finished = walk_unknown(dir.path(), &listing, &Known::new(), 2, |path| {
        let mut small = started.lock().unwrap();
        match path.file_name().unwrap().to_str().unwrap() {
            "small" => {
                *small = true;
                changed.notify_one();
            }
            "slow" => {
                let (seen, _) = changed
                    .wait_timeout_while(small, Duration::from_secs(5), |seen| !*seen)
                    .unwrap();
                assert!(
                    *seen,
                    "another worker must finish small while slow is still walking"
                );
            }
            _ => {}
        }
        DirSize {
            bytes: 10,
            partial: false,
        }
    });
    assert!(finished
        .iter()
        .all(|slot| slot.is_some_and(|result| result.cached.is_some())));
}

#[test]
fn sort_stats_and_display_sizes_agree_for_files_and_symlinks() {
    let dir = TestDir::new("size-sort-stat");
    dir.file("regular", "more bytes than the link name");
    dir.dir("folder");
    std::os::unix::fs::symlink("regular", dir.join("linked-file")).unwrap();
    std::os::unix::fs::symlink("folder", dir.join("linked-folder")).unwrap();
    let mut listing = Listing::new();
    for name in ["regular", "linked-file", "linked-folder"] {
        listing.push(name, false);
    }
    let (sorted, _) = crate::backend::meta::stat_all(dir.path(), &listing);
    let (displayed, _) = crate::backend::meta::stat_range(dir.path(), &listing, 0, listing.len());
    assert_eq!(
        sorted.iter().map(|stat| stat.size).collect::<Vec<_>>(),
        displayed.iter().map(|meta| meta.size).collect::<Vec<_>>()
    );
    assert_eq!((sorted[1].size, sorted[2].size), (7, 6));
    assert!(displayed[2].target_is_dir);
}
