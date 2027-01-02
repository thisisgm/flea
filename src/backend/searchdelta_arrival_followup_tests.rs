use super::super::finish_thumbnail;
use super::{extend_search_listing, hold_thumbnail, refill_rows, statx, R2NoopHarness, TestDir};
use crate::backend::searchdelta::{apply_meta_delta, noop_r2_tests::queue_can_hold};
use crate::backend::searchwatch::Core;
use std::{fs, os::unix::fs::MetadataExt, path::Path};

const BACKLOG_READ_LIMIT: usize = 2;
const BACKLOG_CLOSE_PAIRS: usize = 256;
// The close pairs plus the alias delete, create and close.
const BACKLOG_EVENTS: usize = 2 * BACKLOG_CLOSE_PAIRS + 3;

#[derive(Clone, Copy)]
enum FollowUp {
    Replace,
    Delete,
    Move,
    Backlog,
    Interrupted,
    Unrelated,
    Empty,
}

fn assert_split_arrival(follow_up: FollowUp) {
    if matches!(follow_up, FollowUp::Backlog) && !queue_can_hold(BACKLOG_EVENTS, "arrival backlog")
    {
        return;
    }
    let dir = TestDir::new("split-arrival");
    let needle = dir.isolated_file("needle.jpg", "old");
    dir.isolated_file("needle_z.jpg", "next");
    let alias = "noise/other";
    dir.dir("noise");
    dir.isolated_file(alias, "occupied");
    let replacement = dir.isolated_file("noise/.replacement", "unrelated");
    let backlog = matches!(follow_up, FollowUp::Backlog).then(|| {
        ["a", "b"].map(|letter| {
            let name = format!("noise/{}", letter.repeat(255));
            dir.isolated_file(&name, "");
            name
        })
    });
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    h.st.search_session
        .as_mut()
        .expect("open search")
        .watch
        .as_mut()
        .expect("recursive watch")
        .stop_pump();
    let job = hold_thumbnail(&mut h, &dir, &needle);
    assert!(extend_search_listing(&mut h.st, 2));
    assert!(refill_rows(&mut h, 1, 1).contains("needle_z.jpg"));
    h.out.clear();

    let quiet = matches!(follow_up, FollowUp::Unrelated | FollowUp::Empty);
    let stage = dir.join("noise/.stage");
    if quiet {
        dir.isolated_file("noise/.stage", "single link");
    } else {
        fs::hard_link(&needle, &stage).expect("link displayed inode");
    }
    fs::rename(stage, dir.join(alias)).expect("publish arrival");
    if !quiet {
        dir.isolated_write(alias, "");
    }
    let core = h.watch_core();
    core.flush();
    let mut delta = core.drain();
    assert!(delta.file_arrivals.seen());
    assert!(!delta.file_arrivals.may_link());
    let original_links = if quiet { 1 } else { 2 };
    assert_eq!(
        fs::metadata(dir.join(alias))
            .expect("arriving alias")
            .nlink(),
        original_links
    );

    if let Some(names) = &backlog {
        // Alternating names defeats coalescing. The 272-byte events fill two 64 KiB reads.
        let status = std::process::Command::new("sh")
            .args([
                "-ec",
                r#"i=0; while [ "$i" -lt "$3" ]; do : >> "$1"; : >> "$2"; i=$((i + 1)); done"#,
                "sh",
            ])
            .args(names.iter().map(|name| dir.join(name)))
            .arg(BACKLOG_CLOSE_PAIRS.to_string())
            .status()
            .expect("queue writable closes");
        assert!(status.success(), "{status}");
    }
    match follow_up {
        FollowUp::Replace => {
            fs::rename(replacement, dir.join(alias)).expect("atomically replace alias");
        }
        FollowUp::Delete | FollowUp::Backlog | FollowUp::Interrupted => {
            fs::remove_file(dir.join(alias)).expect("delete alias");
            dir.isolated_write(alias, "unrelated");
        }
        FollowUp::Move => {
            fs::rename(dir.join(alias), dir.join("noise/.away")).expect("move alias away");
            dir.isolated_write(alias, "unrelated");
        }
        FollowUp::Unrelated => {
            fs::rename(replacement, dir.join("noise/unrelated_other"))
                .expect("arrive at unrelated name");
        }
        FollowUp::Empty => {}
    }
    assert_eq!(
        fs::metadata(dir.join(alias))
            .expect("sampled alias")
            .nlink(),
        1
    );

    let calls = statx::calls::watch(dir.path());
    if matches!(follow_up, FollowUp::Interrupted) {
        Core::with_interrupted_reads(|| core.resolve_arrivals(&mut delta));
    } else if backlog.is_some() {
        Core::with_follow_up_read_limit(BACKLOG_READ_LIMIT, || core.resolve_arrivals(&mut delta));
    } else {
        core.resolve_arrivals(&mut delta);
    }
    if backlog.is_some() || matches!(follow_up, FollowUp::Interrupted) {
        let prefix = core.drain();
        assert!(!prefix.kernel_overflow && !prefix.failed && !prefix.file_arrivals.seen());
        assert!(!prefix.row_touches.contains_key(Path::new(alias)));
        if let Some(names) = &backlog {
            assert!(names
                .iter()
                .all(|name| prefix.row_touches.contains_key(Path::new(name))));
        }
        core.flush();
        let tail = core.drain();
        assert!(!tail.kernel_overflow && !tail.failed && tail.file_arrivals.may_link());
        assert!(tail.row_touches.contains_key(Path::new(alias)));
        if backlog.is_some() {
            eprintln!("queued {BACKLOG_EVENTS} events, alias departure in unread tail, no kernel overflow");
        }
    }
    let uncertain = delta.file_arrivals.may_link();
    apply_meta_delta(&mut h.out, &mut h.st, &h.tb, &h.pool, delta);
    let wire = String::from_utf8(std::mem::take(&mut h.out)).expect("listing wire");
    if quiet {
        assert!(!uncertain);
        assert_eq!(h.st.generation, 1);
        assert!(wire.is_empty(), "{wire}");
        assert!(calls.for_name("needle.jpg").is_empty());
        assert!(calls.for_name("needle_z.jpg").is_empty());
        h.close();
    } else {
        let completion = finish_thumbnail(&mut h, &dir, job);
        let completions = String::from_utf8_lossy(&completion);
        let listings = wire.matches(r#""t":"listed""#).count();
        let stale = completions.matches(r#""t":"thumbed""#).count();
        eprintln!(
            "uncertain={uncertain} generation={} listings={listings} stale={stale}",
            h.st.generation
        );
        assert_eq!(
            (uncertain, h.st.generation, listings, stale),
            (true, 2, 1, 0),
            "{wire}{completions}"
        );
        assert!(completion.is_empty(), "{completions}");
        h.close();
    }
}

#[test]
fn split_arrival_atomic_replacement_retires_thumbnail() {
    assert_split_arrival(FollowUp::Replace);
}

#[test]
fn split_arrival_deleted_then_recreated_retires_thumbnail() {
    assert_split_arrival(FollowUp::Delete);
}

#[test]
fn split_arrival_moved_then_recreated_retires_thumbnail() {
    assert_split_arrival(FollowUp::Move);
}

#[test]
fn split_arrival_unread_departure_retires_thumbnail() {
    assert_split_arrival(FollowUp::Backlog);
}

#[test]
fn split_arrival_interrupted_follow_up_retires_thumbnail() {
    assert_split_arrival(FollowUp::Interrupted);
}

#[test]
fn split_arrival_unrelated_arrival_stays_quiet() {
    assert_split_arrival(FollowUp::Unrelated);
}

#[test]
fn split_arrival_empty_queue_stays_quiet() {
    assert_split_arrival(FollowUp::Empty);
}

#[path = "searchdelta_unrelated_save_tests.rs"]
mod unrelated_save;
