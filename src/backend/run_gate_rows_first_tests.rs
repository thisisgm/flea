// Regression tests for remote sort first-window interruption and reader panic recovery.
use super::*;

#[test]
fn interrupting_remote_sort_first_window_emits_no_orphaned_listed_line() {
    let Pane {
        mut l,
        share,
        local,
        _body,
    } = pane("rungate-rows-sort-first-interrupt");
    let before_gen = l.st.generation;
    l.request(r#"{"c":"sort","by":"size","desc":true,"first":2}"#);
    let sorted = l.wait(is_rows);
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    assert!(l.feed(sorted) == Control::Continue);
    assert!(
        l.gate.reading(),
        "the sort's first-window read holds the gate"
    );
    reached(&hold);
    assert!(
        l.said().is_empty(),
        "listed must not be emitted before the first window lands"
    );
    assert_eq!(
        l.st.generation, before_gen,
        "st.generation must not move before the sort's first window lands"
    );
    assert!(l.request(&list(&local)) == Control::Continue);
    let said = l.said();
    assert!(
        !hold.over(),
        "the local folder answered while the remote first-window read was still held"
    );
    assert_eq!(
        kinds(&said),
        ["listed", "rows"],
        "zero orphaned listed line for the abandoned remote folder: {said}"
    );
    assert_eq!(field_str(&said, "path"), Some(text(&local)), "{said}");
    assert!(!l.gate.holds() && l.st.base == local);
    let local_gen = l.st.generation;
    hold.release();
    let late = l.wait(is_rows);
    assert!(l.feed(late) == Control::Continue);
    assert!(l.said().is_empty(), "abandoned first-window landing says nothing");
    assert_eq!(l.st.base, local);
    assert_eq!(l.st.generation, local_gen);
}

#[test]
fn a_panicking_gate_read_answers_error_and_leaves_the_loop_live() {
    let Pane {
        mut l,
        share,
        local,
        _body,
    } = pane("rungate-rows-panic-recovery");
    l.gate.read("window", share.clone(), share.clone(), None, |_permit| {
        panic!("simulated remote reader panic")
    });
    assert!(l.gate.reading(), "gate holds while the reader is out");
    l.request(&list(&local));
    let landed = l.wait(is_rows);
    assert!(l.feed(landed) == Control::Continue);
    assert!(!l.gate.holds(), "gate clears after landing");
    let said = l.said();
    assert!(
        kinds(&said) == ["listed", "rows"],
        "local list already superseded the panicking read and landed cleanly: {said}"
    );
    // Without a superseding list, a panicking read lands an error and unblocks deferred requests.
    l.gate.read("sort", share.clone(), share.clone(), Some(5), |_permit| {
        panic!("simulated sort reader panic")
    });
    assert!(l.gate.reading());
    l.request(r#"{"c":"paths","rows":[0]}"#);
    assert!(l.said().is_empty(), "deferred request waits for the landing");
    let landed = l.wait(is_rows);
    assert!(l.feed(landed) == Control::Continue);
    assert!(!l.gate.holds(), "gate must clear after panicking read lands");
    let said = l.said();
    assert_eq!(kinds(&said), ["error", "paths"], "{said}");
    let first_line = said.lines().next().expect("error line");
    assert_eq!(field_str(first_line, "where").as_deref(), Some("sort"));
    assert_eq!(crate::json::field_usize(first_line, "pickerGen"), Some(5));
}

#[test]
fn repeated_abandoned_reads_enforce_per_mount_limit_until_readers_exit() {
    let Pane {
        mut l,
        share,
        local,
        _body,
    } = pane("rungate-rows-abandoned-cap");
    let (dir1, dir2, dir3) = (share.join("d1"), share.join("d2"), share.join("d3"));
    for dir in [&dir1, &dir2, &dir3] {
        std::fs::create_dir_all(dir).expect("create remote subdir");
        std::fs::write(dir.join("a"), b"1").expect("write a");
        std::fs::write(dir.join("b"), b"22").expect("write b");
    }
    let open = |l: &mut Loop, target: &Path| {
        assert!(l.request(&list(target)) == Control::Continue);
        while l.gate.holds() {
            let landed = l.wait(|e| matches!(e, Event::List(_)));
            assert!(l.feed(landed) == Control::Continue);
        }
        let said = l.said();
        assert_eq!(kinds(&said), ["listed", "rows"], "open {}: {said}", target.display());
    };

    // Abandoned read 1: remote sort held inside its filesystem worker on mount `share`.
    open(&mut l, &dir1);
    let hold1 = scanhold::hold(&text(&dir1), Stage::Rows);
    l.request(SORT);
    assert!(l.gate.reading());
    reached(&hold1);
    assert_eq!(l.gate.row_active(&share), 1);

    // Navigate to dir2 on the same share: abandons read 1, starts remote window (read 2).
    open(&mut l, &dir2);
    assert_eq!(l.gate.row_active(&share), 1, "abandoned read 1 still holds its slot");
    let hold2 = scanhold::hold(&text(&dir2), Stage::Rows);
    l.request(WINDOW);
    assert!(l.gate.reading());
    reached(&hold2);
    assert_eq!(l.gate.row_active(&share), 2);

    // Navigate to dir3 on the same share: abandons read 2; mount is now at cap (2/2).
    open(&mut l, &dir3);
    assert_eq!(l.gate.row_active(&share), 2, "both abandoned reads still hold their slots");

    // A 3rd read on the same mount must be rejected immediately without starting another worker.
    let hold3 = scanhold::hold(&text(&dir3), Stage::Rows);
    let dir3_gen = l.st.generation;
    l.request(SORT);
    settle(&mut l);
    let said = l.said();
    assert_eq!(kinds(&said), ["error"], "at-capacity sort fails cleanly: {said}");
    assert!(
        said.contains(&format!("{} is not responding.", share.display())),
        "error names the stalled mount: {said}"
    );
    assert!(
        hold3.entered.try_recv().is_err(),
        "at-capacity read must not spawn a 3rd filesystem worker"
    );
    assert_eq!(l.st.base, dir3, "listing stays intact after at-capacity refusal");
    assert_eq!(l.st.generation, dir3_gen);
    assert_eq!(l.gate.row_active(&share), 2);
    drop(hold3);

    // Local folders still open immediately while the remote mount is at capacity.
    open(&mut l, &local);
    assert_eq!(l.st.base, local);

    // Releasing read 1 frees one slot once its worker thread actually exits.
    hold1.release();
    let late1 = l.wait(is_rows);
    assert!(l.feed(late1) == Control::Continue);
    assert!(l.said().is_empty(), "abandoned read 1 says nothing on landing");
    assert_eq!(l.gate.row_active(&share), 1, "slot frees when abandoned read 1 exits");

    // With one slot freed, dir3 can sort cleanly again.
    open(&mut l, &dir3);
    l.request(SORT);
    settle(&mut l);
    let said = l.said();
    assert_eq!(kinds(&said), ["listed"], "sort succeeds once a slot freed: {said}");
    assert_eq!(l.gate.row_active(&share), 1);

    // Release read 2 and confirm all permits return to zero.
    hold2.release();
    let late2 = l.wait(is_rows);
    assert!(l.feed(late2) == Control::Continue);
    assert!(l.said().is_empty());
    assert_eq!(l.gate.row_active(&share), 0);
}

#[test]
fn capped_remote_sort_first_window_answers_sort_error_and_leaves_listing_intact() {
    let Pane {
        mut l,
        share,
        _body,
        ..
    } = pane("rungate-rows-sort-first-capped");
    let before_gen = l.st.generation;
    l.request(r#"{"c":"sort","by":"size","desc":true,"first":2}"#);
    // Let the remote sort phase complete and drop its permit before ask_first runs.
    let sorted = l.wait(is_rows);
    assert_eq!(l.gate.row_active(&share), 0);

    // Saturate the mount's per-mount reader cap right before ask_first acquires a permit.
    let mut held = Vec::new();
    while let Some(permit) = l.gate.acquire_row_permit(share.clone()) {
        held.push(permit);
    }
    assert!(!held.is_empty(), "mount cap must hold at least one permit");

    assert!(l.feed(sorted) == Control::Continue);
    assert!(
        l.gate.reading(),
        "rejected first-window read queues a failure landing on the gate"
    );
    l.request(r#"{"c":"paths","rows":[0]}"#);
    assert!(l.said().is_empty(), "deferred request waits for the failure landing");

    let failed = l.wait(is_rows);
    assert!(l.feed(failed) == Control::Continue);
    assert!(!l.gate.holds(), "gate clears after first-window sort refusal");
    let said = l.said();
    assert_eq!(
        kinds(&said),
        ["error", "paths"],
        "rejected first-window sort emits no orphaned listed line and unblocks deferred requests: {said}"
    );
    let error_line = said.lines().next().expect("error line");
    assert_eq!(
        field_str(error_line, "where").as_deref(),
        Some("sort"),
        "failed sort first-window must answer with where=sort so the client clears its queued sort: {error_line}"
    );
    assert!(
        error_line.contains(&format!("{} is not responding.", share.display())),
        "at-cap error names the stalled mount: {error_line}"
    );
    assert_eq!(
        l.st.generation, before_gen,
        "unpublished sort must not advance generation when its first-window read is refused"
    );

    // Releasing the cap lets the next remote sort with first rows succeed normally.
    drop(held);
    assert_eq!(l.gate.row_active(&share), 0);
    l.request(r#"{"c":"sort","by":"size","desc":true,"first":2}"#);
    settle(&mut l);
    let said = l.said();
    assert_eq!(
        kinds(&said),
        ["listed", "rows"],
        "sort succeeds once slots return: {said}"
    );
    assert_eq!(l.st.generation, before_gen + 1);
}

#[test]
fn refused_listpaths_invalidates_rows_reordered_by_search_cancellation() {
    let mut l = Loop::new("listpaths-search-order");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&l.dir.join("share")));
    // The weaker root match arrives first. Leave enough descendants to keep the walk open.
    l.dir.dir("local/sub/a/b/c/d");
    l.dir.file("local/xhit", "");
    l.dir.file("local/sub/hit", "");
    let path = crate::json::escape(&text(&l.dir.join("local")));
    l.request(&format!(r#"{{"c":"search","path":"{path}","query":"hit"}}"#));
    assert_eq!(kinds(&l.said()), ["listed"]);
    assert!(!l.st.search.as_mut().unwrap().step(&mut l.st.listing));
    assert_eq!(l.st.listing.name(0), "xhit");
    let before = l.st.generation;

    let mut held = Vec::new();
    while let Some(permit) = l.gate.acquire_row_permit("/".into()) {
        held.push(permit);
    }
    l.request(r#"{"c":"listpaths","paths":[],"first":10}"#);
    assert_eq!(kinds(&l.said()), ["searched"]);
    assert_eq!(l.st.listing.name(0), "sub/hit");
    let failed = l.wait(is_rows);
    assert!(l.feed(failed) == Control::Continue);
    let error = l.said();
    assert_eq!(field_str(&error, "where").as_deref(), Some("listpaths"));
    assert_eq!(l.st.generation, before + 1);

    l.request(&format!(r#"{{"c":"paths","rows":[0],"listing":{before}}}"#));
    let refused = l.said();
    assert_eq!(kinds(&refused), ["error"]);
    assert_eq!(field_str(&refused, "where").as_deref(), Some("stale"));
}
