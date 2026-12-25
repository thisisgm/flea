use super::*;
use crate::backend::testdir::TestDir;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn now_plus(ms: u64) -> Instant {
    Instant::now() + Duration::from_millis(ms)
}

#[test]
fn counts_empty_single_and_first_level_only_without_recursing_and_respects_hidden() {
    let dir = TestDir::new("dircount-levels");
    let empty = dir.path().join("empty");
    let single = dir.path().join("single");
    let nested = dir.path().join("nested");
    let only_hidden = dir.path().join("only_hidden");
    fs::create_dir(&empty).unwrap();
    fs::create_dir(&single).unwrap();
    fs::write(single.join("a.txt"), b"hello").unwrap();

    fs::create_dir_all(nested.join("sub/deep/deeper")).unwrap();
    for i in 0..20 {
        fs::write(nested.join(format!("sub/deep/f{i}.txt")), b"x").unwrap();
    }
    fs::write(nested.join("top.txt"), b"1").unwrap();
    fs::write(nested.join(".hidden"), b"2").unwrap();
    symlink("nowhere", nested.join("broken_link")).unwrap();

    fs::create_dir(&only_hidden).unwrap();
    fs::create_dir(only_hidden.join(".git")).unwrap();

    assert_eq!(
        count_children(&empty, false, now_plus(2000), &|| false),
        DirCount {
            items: 0,
            partial: false
        }
    );
    assert_eq!(
        count_children(&single, false, now_plus(2000), &|| false),
        DirCount {
            items: 1,
            partial: false
        }
    );
    // With show_hidden=false: skips .hidden -> 3 visible direct children (sub, top.txt, broken_link).
    assert_eq!(
        count_children(&nested, false, now_plus(2000), &|| false),
        DirCount {
            items: 3,
            partial: false
        }
    );
    // With show_hidden=true: includes .hidden -> 4 direct children, never recursing into sub/deep.
    assert_eq!(
        count_children(&nested, true, now_plus(2000), &|| false),
        DirCount {
            items: 4,
            partial: false
        }
    );
    // Folder containing only .git reads 0 items when hidden is off, 1 when hidden is on.
    assert_eq!(
        count_children(&only_hidden, false, now_plus(2000), &|| false),
        DirCount {
            items: 0,
            partial: false
        }
    );
    assert_eq!(
        count_children(&only_hidden, true, now_plus(2000), &|| false),
        DirCount {
            items: 1,
            partial: false
        }
    );
}

#[test]
fn unreadable_missing_and_cancelled_report_partial() {
    let dir = TestDir::new("dircount-partial");
    let missing = dir.path().join("nope");
    assert_eq!(
        count_children(&missing, false, now_plus(2000), &|| false),
        DirCount {
            items: 0,
            partial: true
        }
    );

    let populated = dir.path().join("pop");
    fs::create_dir(&populated).unwrap();
    fs::write(populated.join("a"), b"1").unwrap();
    let stop = AtomicBool::new(true);
    assert_eq!(
        count_children(&populated, false, now_plus(2000), &|| {
            stop.load(Ordering::Relaxed)
        }),
        DirCount {
            items: 0,
            partial: true
        }
    );

    // Symlink to a directory is not followed (O_NOFOLLOW -> ELOOP -> partial)
    let link = dir.path().join("dirlink");
    symlink(&populated, &link).unwrap();
    assert_eq!(
        count_children(&link, false, now_plus(2000), &|| false),
        DirCount {
            items: 0,
            partial: true
        }
    );

    // Unreadable directory (skip if running as root)
    if unsafe { libc::geteuid() } != 0 {
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("secret"), b"x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let res = count_children(&locked, false, now_plus(2000), &|| false);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            res,
            DirCount {
                items: 0,
                partial: true
            }
        );
    }
}

#[test]
fn refuses_automounts_network_mounts_and_gvfs_without_opening() {
    let d = TestDir::new("dircount-mounts");
    let sleeping = d.dir("sleeping share");
    d.file("sleeping share/payload", "x");
    let escaped = sleeping.to_string_lossy().replace(' ', "\\040");
    let autofs_mounts = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n2 1 0:42 / {escaped} rw - autofs systemd-1 rw\n"
    );
    assert_eq!(
        count_children_in(&sleeping, false, now_plus(2000), &|| false, &autofs_mounts),
        DirCount {
            items: 0,
            partial: true
        },
        "autofs mount path must be refused without opening"
    );

    // Kernel automount attribute alone also refuses the row.
    let attr_dir = d.dir("attr-autofs");
    d.file("attr-autofs/payload", "x");
    let _fake = crate::backend::dirsize::stat::fake::mount(&attr_dir, true, None);
    assert_eq!(
        count_children_in(&attr_dir, false, now_plus(2000), &|| false, ""),
        DirCount {
            items: 0,
            partial: true
        },
        "kernel automount attribute must be refused without opening"
    );

    // Network filesystem mount (nfs4 / cifs) is refused without opening.
    let net_dir = d.dir("nas");
    d.file("nas/movie.mkv", "x");
    let net_mounts = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n2 1 0:43 / {} rw - cifs //nas/share rw\n",
        net_dir.display()
    );
    assert_eq!(
        count_children_in(&net_dir, false, now_plus(2000), &|| false, &net_mounts),
        DirCount {
            items: 0,
            partial: true
        },
        "network mount must be refused without opening"
    );

    // Symlinked alias pointing at an autofs device is refused via fstype_for_dev.
    let linked_target = d.dir("parent/sleeping");
    d.file("parent/sleeping/payload", "x");
    let alias = d.join("alias");
    symlink(d.join("parent"), &alias).unwrap();
    let dev =
        crate::backend::mountinfo::dev_majmin(linked_target.symlink_metadata().unwrap().dev());
    let dev_mounts = format!("2 1 {dev} / /unrelated rw - autofs systemd-1 rw\n");
    assert_eq!(
        count_children_in(
            &alias.join("sleeping"),
            false,
            now_plus(2000),
            &|| false,
            &dev_mounts
        ),
        DirCount {
            items: 0,
            partial: true
        }
    );
}

#[test]
fn mode_parser_defaults_to_size_and_reads_items_and_hidden() {
    assert_eq!(
        DirSizeMode::from_line(r#"{"c":"dirsize","rows":[0]}"#),
        DirSizeMode::Size
    );
    assert_eq!(
        DirSizeMode::from_line(r#"{"c":"dirsize","mode":"size","rows":[0]}"#),
        DirSizeMode::Size
    );
    assert_eq!(
        DirSizeMode::from_line(r#"{"c":"dirsize","mode":"items","rows":[0]}"#),
        DirSizeMode::Items { hidden: false }
    );
    assert_eq!(
        DirSizeMode::from_line(r#"{"c":"dirsize","mode":"items","hidden":true,"rows":[0]}"#),
        DirSizeMode::Items { hidden: true }
    );
}

#[test]
fn dircount_worker_and_cache_stay_isolated_and_reset_on_hidden_toggle() {
    use crate::backend::dirsize::CachedSize;
    use crate::backend::dirsizereq::{queue_dircounts, report_done, start_next};
    use crate::backend::dirsizeworker::Worker;
    use crate::backend::events::{channel, Event};
    use crate::backend::state::State;

    let sandbox = TestDir::new("dircount-worker");
    let sub = sandbox.path().join("alpha");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("one.txt"), b"1").unwrap();
    fs::write(sub.join("two.txt"), b"2").unwrap();
    fs::write(sub.join(".dot"), b"3").unwrap();

    let (events, rx) = channel();
    let mut st = State::new(Worker::new(events));
    st.base = sandbox.path().to_path_buf();
    st.listing.push("alpha", true);
    st.generation = 5;
    // Seed a recursive byte size for row 0; item counts must never overwrite or read it.
    st.dirsizes.insert(0, CachedSize::Unpinned(4096));

    let mut out = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);

    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    assert_eq!(done.mode, DirSizeMode::Items { hidden: false });
    report_done(&mut out, &mut st, done);
    let line = String::from_utf8(out).unwrap();
    assert!(
        line.contains(r#""items":2"#),
        "expected 2 visible direct children, got {line}"
    );
    assert!(
        !line.contains(r#""bytes""#),
        "item-count reply must not emit bytes: {line}"
    );
    assert_eq!(crate::json::field_usize(&line, "listing"), Some(5));
    // Recursive dirsizes cache stays untouched.
    assert_eq!(st.dirsizes.get(&0), Some(&CachedSize::Unpinned(4096)));

    // Second request with same hidden flag verifies the cached stamp on the bounded worker.
    let mut cached = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: false });
    start_next(&mut st);
    let Event::DirSize(done_cached) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected cached DirSize event");
    };
    report_done(&mut cached, &mut st, done_cached);
    let cached_line = String::from_utf8(cached).unwrap();
    assert!(
        cached_line.contains(r#""items":2"#),
        "expected cached items:2, got {cached_line}"
    );

    // Toggling show_hidden to true clears st.dircounts and recounts including .dot.
    let mut out_hidden = Vec::new();
    queue_dircounts(&mut st, &[0], DirSizeMode::Items { hidden: true });
    assert!(
        st.dircounts.is_empty(),
        "toggling hidden must clear stale cached count"
    );
    start_next(&mut st);
    let Event::DirSize(done_hidden) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected DirSize event");
    };
    assert_eq!(done_hidden.mode, DirSizeMode::Items { hidden: true });
    report_done(&mut out_hidden, &mut st, done_hidden);
    let hidden_line = String::from_utf8(out_hidden).unwrap();
    assert!(
        hidden_line.contains(r#""items":3"#),
        "expected 3 children with hidden=true, got {hidden_line}"
    );
}

#[test]
fn size_sort_and_list_in_items_mode_never_panic_across_all_flag_combinations() {
    use crate::backend::mime::Db;
    use crate::backend::scan::scan;

    let sandbox = TestDir::new("dircount-sort-combos");
    let a = sandbox.path().join("a_dir");
    let b = sandbox.path().join("b_dir");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    // Larger nested file in a_dir so a recursive walk would differ from name-tiebreak order.
    fs::write(a.join("huge.bin"), vec![0u8; 16_384]).unwrap();
    fs::write(b.join("small.bin"), vec![0u8; 10]).unwrap();
    fs::write(sandbox.path().join("tiny.txt"), b"x").unwrap();
    fs::write(sandbox.path().join("huge.txt"), vec![0u8; 2048]).unwrap();

    let mime = Db::load();
    for cmd in ["list", "sort"] {
        for folders_first in [true, false] {
            for group_by_kind in [false, true] {
                let mut listing = scan(sandbox.path().to_str().unwrap(), false).unwrap().0;
                let line = format!(
                    r#"{{"c":"{cmd}","by":"size","desc":true,"foldersFirst":{folders_first},"groupByKind":{group_by_kind},"hiddenLast":false,"folderSize":"items"}}"#
                );
                let (_, _, seed) =
                    crate::backend::ordering::request(&mut listing, sandbox.path(), &mime, &line)
                        .unwrap();
                assert!(
                    seed.is_empty(),
                    "items mode must skip recursive walks ({cmd}, foldersFirst={folders_first}, groupByKind={group_by_kind})"
                );
                let names: Vec<_> = (0..listing.len())
                    .map(|i| listing.name(i).to_owned())
                    .collect();
                let huge_pos = names.iter().position(|n| n == "huge.txt").unwrap();
                let tiny_pos = names.iter().position(|n| n == "tiny.txt").unwrap();
                assert!(
                    huge_pos < tiny_pos,
                    "files must still sort by size desc for {line}: {names:?}"
                );
            }
        }
    }
}

#[test]
fn parse_request_distinguishes_size_and_items_dirsize_modes() {
    use crate::backend::proto::{parse_request, Request};

    match parse_request(r#"{"c":"dirsize","rows":[4,9]}"#) {
        Request::DirSize { rows, mode } => {
            assert_eq!(rows, vec![4, 9]);
            assert_eq!(mode, DirSizeMode::Size);
        }
        _ => panic!("expected DirSize size"),
    }
    match parse_request(r#"{"c":"dirsize","mode":"items","rows":[2]}"#) {
        Request::DirSize { rows, mode } => {
            assert_eq!(rows, vec![2]);
            assert_eq!(mode, DirSizeMode::Items { hidden: false });
        }
        _ => panic!("expected DirSize items"),
    }
    match parse_request(r#"{"c":"dirsize","mode":"items","hidden":true,"rows":[2]}"#) {
        Request::DirSize { rows, mode } => {
            assert_eq!(rows, vec![2]);
            assert_eq!(mode, DirSizeMode::Items { hidden: true });
        }
        _ => panic!("expected DirSize items hidden"),
    }
}
