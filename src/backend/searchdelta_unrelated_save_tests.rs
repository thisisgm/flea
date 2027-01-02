use super::{R2NoopHarness, TestDir};
use std::fs;
use std::path::Path;

fn make_report_fixture(name: &str) -> TestDir {
    let dir = TestDir::new(name);
    dir.dir("docs");
    dir.dir("work/app");
    dir.dir("work/other");
    dir.dir(".cache/app");
    for i in 0..60 {
        dir.isolated_file(&format!("docs/report_{i:02}.txt"), "x");
    }
    dir
}

#[test]
fn unrelated_save_and_burst_stay_silent_on_cold_search_window() {
    for (hidden, other) in [
        (false, "work/app"),
        (true, "work/app"),
        (true, ".cache/app"),
    ] {
        let dir = make_report_fixture("unrelated-save-cold");
        let mut h = R2NoopHarness::open(&dir, "report_", 40, hidden);
        h.st.search_session
            .as_mut()
            .expect("open search")
            .watch
            .as_mut()
            .expect("recursive watch")
            .stop_pump();
        let gen_before = h.st.generation;
        assert_eq!(h.st.listing.len(), 40);

        let a = dir.join(&format!("{other}/a.tmp"));
        let b = dir.join(&format!("{other}/b.tmp"));

        // Seed b.tmp via create + rename (probe.py steps 1-3).
        dir.isolated_write(&format!("{other}/a.tmp"), "1");
        h.watch_core().flush();
        assert!(
            h.drain_worker_delta().is_empty(),
            "unrelated create ({hidden}, {other})"
        );

        fs::rename(&a, &b).expect("rename a.tmp to b.tmp");
        h.watch_core().flush();
        assert!(
            h.drain_worker_delta().is_empty(),
            "unrelated rename ({hidden}, {other})"
        );
        assert_eq!(h.st.generation, gen_before);

        // Atomic save over existing b.tmp (probe.py step 4: unrelated-save).
        dir.isolated_write(&format!("{other}/a.tmp"), "3");
        fs::rename(&a, &b).expect("atomic replace a.tmp -> b.tmp");
        h.watch_core().flush();
        let wire = h.drain_worker_delta();
        assert!(
            wire.is_empty(),
            "unrelated-save must stay silent ({hidden}, {other}): {wire}"
        );
        assert_eq!(h.st.generation, gen_before);

        // Cross-folder atomic save of unrelated files stays silent too.
        let cross_dst = dir.join("work/other/b.tmp");
        dir.isolated_write("work/other/b.tmp", "seed");
        h.watch_core().flush();
        assert!(h.drain_worker_delta().is_empty());
        dir.isolated_write(&format!("{other}/a.tmp"), "4");
        fs::rename(&a, &cross_dst).expect("cross-folder replace");
        h.watch_core().flush();
        let cross_wire = h.drain_worker_delta();
        assert!(
            cross_wire.is_empty(),
            "cross-folder unrelated-save must stay silent ({hidden}, {other}): {cross_wire}"
        );
        assert_eq!(h.st.generation, gen_before);

        // Burst of 2000 unrelated files on the still-cold row cache stays silent (probe.py step 8).
        for i in 0..2000 {
            let p = dir.join(&format!("{other}/n{i}"));
            fs::write(p, "").expect("burst create");
        }
        h.watch_core().flush();
        let burst_wire = h.drain_worker_delta();
        assert!(
            burst_wire.is_empty(),
            "unrelated 2000-file burst must stay silent ({hidden}, {other}): {burst_wire}"
        );
        assert_eq!(h.st.generation, gen_before);
        h.close();
    }
}

#[test]
fn renamed_hard_link_to_displayed_file_still_refreshes() {
    let dir = make_report_fixture("renamed-hard-link");
    dir.isolated_file("work/app/b.tmp", "seed");
    let mut h = R2NoopHarness::open(&dir, "report_", 40, false);
    h.st.search_session
        .as_mut()
        .expect("open search")
        .watch
        .as_mut()
        .expect("recursive watch")
        .stop_pump();
    let gen_before = h.st.generation;

    let needle = dir.join("docs/report_00.txt");
    let stage = dir.join("work/app/a.tmp");
    let dst = dir.join("work/app/b.tmp");
    fs::hard_link(&needle, &stage).expect("hard link displayed row");
    dir.isolated_write("work/app/a.tmp", "updated");
    fs::rename(&stage, &dst).expect("rename hard link over b.tmp");
    h.watch_core().flush();

    let wire = h.drain_worker_delta();
    assert!(
        !wire.is_empty(),
        "hard-link atomic replace of displayed row must refresh"
    );
    assert!(h.st.generation > gen_before);
    h.close();
}

#[test]
fn rename_into_and_out_of_search_query_updates_results() {
    let dir = make_report_fixture("rename-match-transitions");
    let mut h = R2NoopHarness::open(&dir, "report_", 40, false);
    h.st.search_session
        .as_mut()
        .expect("open search")
        .watch
        .as_mut()
        .expect("recursive watch")
        .stop_pump();
    let g1 = h.st.generation;

    // 1. Non-matching file renamed to a matching name MUST update.
    let tmp = dir.isolated_write("work/app/tmp_stage", "new");
    fs::rename(&tmp, dir.join("docs/report_new.txt")).expect("rename into match");
    h.watch_core().flush();
    let into_wire = h.drain_worker_delta();
    assert!(
        into_wire.contains(r#""n":61"#),
        "rename into query must update: {into_wire}"
    );
    let g2 = h.st.generation;
    assert!(g2 > g1);

    // 2. Non-matching file atomically replacing an existing matching file MUST update.
    let replace_src = dir.isolated_write("work/app/tmp_replace", "longer-body");
    fs::rename(&replace_src, dir.join("docs/report_00.txt")).expect("replace matching file");
    h.watch_core().flush();
    let replace_wire = h.drain_worker_delta();
    assert!(
        replace_wire.contains(r#""s":11"#),
        "atomic replace over matching file must publish updated size: {replace_wire}"
    );
    let g3 = h.st.generation;
    assert!(g3 > g2);

    // 3. Matching file renamed to a non-matching name MUST update.
    fs::rename(
        dir.join("docs/report_01.txt"),
        dir.join("work/app/other.txt"),
    )
    .expect("rename out of match");
    h.watch_core().flush();
    let out_wire = h.drain_worker_delta();
    assert!(
        out_wire.contains(r#""n":60"#),
        "rename out of query must update: {out_wire}"
    );
    assert!(h.st.generation > g3);
    h.close();
}

#[test]
fn directory_rename_updates_search_results() {
    let dir = make_report_fixture("dir-rename-search");
    dir.dir("sub");
    dir.isolated_file("sub/report_inside.txt", "x");
    let mut h = R2NoopHarness::open(&dir, "report_", 40, false);
    h.st.search_session
        .as_mut()
        .expect("open search")
        .watch
        .as_mut()
        .expect("recursive watch")
        .stop_pump();
    let g1 = h.st.generation;

    // Rename directory containing a matching file (IN_ISDIR).
    fs::rename(dir.join("sub"), dir.join("sub_moved")).expect("rename directory");
    h.watch_core().flush();
    let wire = h.drain_worker_delta();
    assert!(
        !wire.is_empty(),
        "directory rename with matching child must update"
    );
    assert!(h.st.generation > g1);
    let answer =
        h.st.search_session
            .as_mut()
            .expect("session")
            .query(2, "report_inside", 10)
            .expect("query");
    assert_eq!(answer.total, 1);
    assert_eq!(answer.rows[0].0, "sub_moved/report_inside.txt");

    // Restore standing query and rename directory itself to a matching name.
    let restored =
        h.st.search_session
            .as_mut()
            .expect("session")
            .query(3, "report_", 40)
            .expect("query");
    crate::backend::searchreq::emit_session_answer(
        &mut h.out, &mut h.st, &h.tb, &h.pool, &restored,
    );
    h.out.clear();
    let g2 = h.st.generation;

    fs::rename(dir.join("sub_moved"), dir.join("report_dir")).expect("rename dir to match");
    h.watch_core().flush();
    let dir_wire = h.drain_worker_delta();
    assert!(
        dir_wire.contains("report_dir"),
        "renaming dir to match must update: {dir_wire}"
    );
    assert!(h.st.generation > g2);
    assert!(Path::new(&dir.join("report_dir/report_inside.txt")).exists());
    h.close();
}

#[test]
fn split_burst_unrelated_save_stays_silent_and_hard_link_refreshes() {
    for is_hard_link in [false, true] {
        let dir = make_report_fixture("split-unrelated-save");
        dir.isolated_file(".cache/app/b.tmp", "seed");
        let mut h = R2NoopHarness::open(&dir, "report_", 40, true);
        h.st.search_session
            .as_mut()
            .expect("open search")
            .watch
            .as_mut()
            .expect("recursive watch")
            .stop_pump();
        let gen_before = h.st.generation;

        let a = dir.join(".cache/app/a.tmp");
        let b = dir.join(".cache/app/b.tmp");
        if is_hard_link {
            fs::hard_link(dir.join("docs/report_00.txt"), &a).expect("hard link displayed row");
            dir.isolated_write(".cache/app/a.tmp", "updated");
        } else {
            dir.isolated_write(".cache/app/a.tmp", "3");
        }

        // First burst drains IN_CREATE(a.tmp) before os.replace(a.tmp, b.tmp) lands in pending.
        let core = h.watch_core();
        core.flush();
        let mut delta = core.drain();
        assert!(delta.file_arrivals.seen() && !delta.file_arrivals.may_link());

        fs::rename(&a, &b).expect("split-burst replace a.tmp -> b.tmp");
        core.resolve_arrivals(&mut delta);
        assert_eq!(delta.file_arrivals.may_link(), is_hard_link);

        crate::backend::searchdelta::apply_meta_delta(&mut h.out, &mut h.st, &h.tb, &h.pool, delta);
        let first_wire = String::from_utf8(std::mem::take(&mut h.out)).expect("wire");
        let second_wire = h.drain_worker_delta();
        if is_hard_link {
            assert!(
                !first_wire.is_empty() || !second_wire.is_empty(),
                "split-burst hard link must refresh"
            );
            assert!(h.st.generation > gen_before);
        } else {
            assert!(
                first_wire.is_empty() && second_wire.is_empty(),
                "split-burst unrelated-save must stay silent: {first_wire}{second_wire}"
            );
            assert_eq!(h.st.generation, gen_before);
        }
        h.close();
    }
}
