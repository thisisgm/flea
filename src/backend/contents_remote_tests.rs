#[path = "contents_paced_tests.rs"]
mod paced;
use super::*;
use crate::backend::contentsreq::away::{self, Stage};
use crate::backend::{contents, contentsreq, iomount};

fn remote_body(path: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
        path.display()
    )
}

fn remote_fixture() -> (Fixture, PathBuf) {
    let mut f = Fixture::new();
    let local = f.root.join("local_dir");
    let remote = f.root.join("remote_dir");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::create_dir_all(&remote).unwrap();
    std::fs::write(local.join("loc.txt"), "local file\n").unwrap();
    std::fs::write(remote.join("a.txt"), "needle alpha\n").unwrap();
    std::fs::write(remote.join("b.txt"), "needle beta\nlonger content\n").unwrap();
    f.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","hidden":false,"gen":1,"count":10}}"#,
        escape(&remote.to_string_lossy())
    ));
    f.finish();
    assert_eq!(f.st.listing.len(), 2);
    f.out.clear();
    (f, local)
}

fn drain_contents_rows(f: &mut Fixture) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.st.contents.away.reading() {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = f.rx.recv_timeout(left).expect("contents rows must land");
        f.event(event);
    }
}

#[test]
fn remote_contents_window_and_sort_leave_the_loop() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let (mut f, _local) = remote_fixture();
    let remote = f.st.base.clone();
    let _body = iomount::test_hold_body(remote_body(&remote));

    f.request(r#"{"c":"window","start":0,"count":10}"#);
    assert!(
        f.text().is_empty(),
        "remote contents window must leave the main loop instead of statting inline: {}",
        f.text()
    );
    drain_contents_rows(&mut f);
    assert!(f.text().contains(r#""t":"rows""#));

    f.out.clear();
    f.request(r#"{"c":"sort","by":"name","desc":true}"#);
    assert!(
        f.text().is_empty(),
        "remote contents sort must leave the main loop instead of running inline: {}",
        f.text()
    );
    drain_contents_rows(&mut f);
    assert!(f.text().contains(r#""t":"listed""#));
    assert!(f.text().contains(r#""t":"rows""#));
}

#[test]
fn remote_contents_window_lets_local_list_pass_while_held() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let (mut f, local) = remote_fixture();
    let remote = f.st.base.clone();
    let _body = iomount::test_hold_body(remote_body(&remote));
    let hold = away::hold(&remote.to_string_lossy(), Stage::Window);

    f.request(r#"{"c":"window","start":0,"count":10}"#);
    assert!(
        f.st.contents.away.reading(),
        "remote contents window must leave the loop"
    );
    hold.entered
        .recv_timeout(Duration::from_secs(5))
        .expect("window worker must reach stat");

    f.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        escape(&local.to_string_lossy())
    ));
    let local_out = f.text();
    assert!(
        local_out.contains(r#""t":"listed""#) && local_out.contains("loc.txt"),
        "local list must open while remote contents window is held: {local_out}"
    );
    assert!(!f.st.contents.away.reading());

    hold.release();
    let late =
        f.rx.recv_timeout(Duration::from_secs(5))
            .expect("abandoned worker still reports its event");
    f.out.clear();
    f.event(late);
    assert!(
        f.text().is_empty(),
        "abandoned remote contents window must not emit late lines: {}",
        f.text()
    );
    assert_eq!(f.st.base, local);
}

#[test]
fn remote_contents_sort_name_and_size_let_local_list_pass_while_held() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    for (by, stage) in [("name", Stage::Window), ("size", Stage::Sort)] {
        let (mut f, local) = remote_fixture();
        let remote = f.st.base.clone();
        let _body = iomount::test_hold_body(remote_body(&remote));
        let hold = away::hold(&remote.to_string_lossy(), stage);

        f.request(&format!(r#"{{"c":"sort","by":"{by}","desc":true}}"#));
        assert!(
            f.st.contents.away.reading(),
            "remote contents sort ({by}) must leave the loop"
        );
        hold.entered
            .recv_timeout(Duration::from_secs(5))
            .expect("sort worker must enter held stage");

        f.request(&format!(
            r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
            escape(&local.to_string_lossy())
        ));
        let local_out = f.text();
        assert!(
            local_out.contains(r#""t":"listed""#) && local_out.contains("loc.txt"),
            "local list must open while remote contents sort ({by}) is held: {local_out}"
        );

        hold.release();
        let late =
            f.rx.recv_timeout(Duration::from_secs(5))
                .expect("abandoned sort worker still reports its event");
        f.out.clear();
        f.event(late);
        assert!(
            f.text().is_empty(),
            "abandoned remote contents sort ({by}) must not emit late lines: {}",
            f.text()
        );
        assert_eq!(f.st.base, local);
    }
}

#[test]
fn remote_contents_window_and_sort_preserve_order_when_queued() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let (mut f, _local) = remote_fixture();
    let remote = f.st.base.clone();
    let _body = iomount::test_hold_body(remote_body(&remote));
    let hold = away::hold(&remote.to_string_lossy(), Stage::Window);

    f.request(r#"{"c":"window","start":0,"count":10}"#);
    hold.entered
        .recv_timeout(Duration::from_secs(5))
        .expect("first window must enter hold");
    f.request(r#"{"c":"sort","by":"name","desc":true}"#);
    f.request(r#"{"c":"window","start":0,"count":10}"#);

    drop(hold);
    drain_contents_rows(&mut f);

    let kinds: Vec<_> = f
        .text()
        .lines()
        .filter_map(|line| field_str(line, "t"))
        .collect();
    assert_eq!(
        kinds,
        vec![
            "contentsmatches",
            "rows",
            "contentsmatches",
            "listed",
            "rows",
            "contentsmatches",
            "rows",
        ],
        "queued remote window + sort + window must answer in order: {}",
        f.text()
    );
    assert_eq!(f.st.listing.name(0), "b.txt");
    assert_eq!(f.st.listing.name(1), "a.txt");
}

#[test]
fn remote_contents_window_fails_closed_when_mount_is_stuck() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let (mut f, _local) = remote_fixture();
    let remote = f.st.base.clone();
    let _body = iomount::test_hold_body(remote_body(&remote));
    let _stuck = iomount::test_hold_stuck(remote.clone());
    let table = iomount::mount_table().unwrap();
    let matches = &f.st.contents.held.as_ref().unwrap().matches;

    iomount::test_reset();
    let Err(err) =
        away::test_stat_remote_window(remote.clone(), table, &f.st.listing, matches, 0, 10)
    else {
        panic!("stuck remote mount must refuse contents window stat");
    };
    assert_eq!(iomount::test_calls(), 1);
    assert_eq!(err.where_, "window");
    assert!(err.msg.contains("is not responding."), "got: {}", err.msg);

    f.out.clear();
    contentsreq::land_window(&mut f.out, &mut f.st, &f.tb, 0, 10, Err(err));
    let out = f.text();
    assert!(out.contains(r#""t":"error""#), "expected error: {out}");
    assert!(
        !out.contains("contentsmatches") && !out.contains(r#""t":"rows""#),
        "failed window must not emit orphaned contentsmatches or rows: {out}"
    );
}

#[test]
fn remote_contents_worker_bounds_root_dev_and_writable_through_iomount() {
    let dir = crate::backend::testdir::TestDir::new("contents-worker-iomount");
    let root = dir.path().to_path_buf();
    let _body = iomount::test_hold_body(remote_body(&root));
    let _stuck = iomount::test_hold_stuck(root.clone());
    let table = iomount::mount_table().unwrap();

    iomount::test_reset();
    let meta_err = contents::worker_root_identity(&root, &table)
        .expect_err("stuck mount must refuse root metadata");
    let write_err = contents::worker_root_writable(&root, &table)
        .expect_err("stuck mount must refuse root dir_writable");
    assert_eq!(iomount::test_calls(), 2);
    assert!(meta_err.contains("is not responding."), "got: {meta_err}");
    assert!(write_err.contains("is not responding."), "got: {write_err}");

    drop(_stuck);
    drop(_body);
    let local_table = iomount::mount_table().unwrap();
    iomount::test_reset();
    contents::worker_root_identity(&root, &local_table).expect("a local folder names its device");
    let writable = contents::worker_root_writable(&root, &local_table).unwrap();
    assert!(writable);
    assert_eq!(iomount::test_calls(), 2);
}

#[test]
fn remote_contents_done_first_window_lets_local_list_pass_while_held() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    let local = f.root.join("local_dir");
    let remote = f.root.join("remote_dir");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::create_dir_all(&remote).unwrap();
    std::fs::write(local.join("loc.txt"), "local file\n").unwrap();
    std::fs::write(remote.join("a.txt"), "needle alpha\n").unwrap();

    f.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","hidden":false,"gen":1,"count":10}}"#,
        escape(&remote.to_string_lossy())
    ));
    let done_event =
        f.rx.recv_timeout(Duration::from_secs(5))
            .expect("contents search worker must finish");
    assert!(matches!(done_event, Event::Contents(_)));

    let _body = iomount::test_hold_body(remote_body(&remote));
    let hold = away::hold(&remote.to_string_lossy(), Stage::Done);
    f.event(done_event);
    assert!(
        f.st.contents.away.reading(),
        "remote contents done first window must leave the loop"
    );
    hold.entered
        .recv_timeout(Duration::from_secs(5))
        .expect("done first-window worker must enter hold");

    f.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        escape(&local.to_string_lossy())
    ));
    let local_out = f.text();
    assert!(
        local_out.contains(r#""t":"listed""#) && local_out.contains("loc.txt"),
        "local list must open while remote contents done window is held: {local_out}"
    );

    hold.release();
    let late =
        f.rx.recv_timeout(Duration::from_secs(5))
            .expect("abandoned done worker still sends its event");
    f.out.clear();
    f.event(late);
    assert!(
        f.text().is_empty(),
        "abandoned done window must not emit late lines: {}",
        f.text()
    );
    assert_eq!(f.st.base, local);
}

// Holds a read of the results, sends what the app sends meanwhile, then opens a local folder.
fn local_list_behind(ask: &str, stage: Stage, waiting: &[&str]) -> (Fixture, away::Hold) {
    let (mut f, local) = remote_fixture();
    let remote = f.st.base.clone();
    let _body = iomount::test_hold_body(remote_body(&remote));
    let hold = away::hold(&remote.to_string_lossy(), stage);
    f.request(ask);
    hold.entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the read is out and held");
    for line in waiting {
        f.request(line);
    }
    assert!(f.text().is_empty(), "every request waits: {}", f.text());
    f.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        escape(&local.to_string_lossy())
    ));
    (f, hold)
}

const WINDOW: &str = r#"{"c":"window","start":0,"count":10}"#;
const SIZE: &str = r#"{"c":"sort","by":"size","desc":true}"#;

// The app sends these without a listing number whenever the cursor moves off a preview still loading.
#[test]
fn a_waiting_thumb_or_thumbcancel_never_holds_a_local_folder() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    for (ask, stage) in [(WINDOW, Stage::Window), (SIZE, Stage::Sort)] {
        for waiting in [
            r#"{"c":"thumbcancel","rows":[0]}"#,
            r#"{"c":"thumb","rows":[0],"cacheOnly":false}"#,
        ] {
            let (f, hold) = local_list_behind(ask, stage, &[waiting]);
            let said = f.text();
            assert!(said.contains("loc.txt"), "{ask} then {waiting}: {said}");
            assert!(!f.st.contents.away.reading());
            hold.release();
        }
    }
}

// Each of these acts on the rows on screen, so it keeps the read and the list behind it waits its turn.
#[test]
fn a_waiting_action_on_unnumbered_rows_keeps_the_results() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    for waiting in [
        r#"{"c":"paths","rows":[0]}"#,
        r#"{"c":"paths","images":0}"#,
        r#"{"c":"menuaction","op":"snapshot","id":1,"rows":[],"cursor":0}"#,
    ] {
        let (mut f, hold) = local_list_behind(WINDOW, Stage::Window, &[waiting]);
        assert!(f.text().is_empty() && f.st.contents.away.reading(), "{waiting}: {}", f.text());
        hold.release();
        drain_contents_rows(&mut f);
        assert!(f.text().contains("loc.txt"), "{waiting}: {}", f.text());
    }
}
