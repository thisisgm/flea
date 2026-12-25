//! A standing answer's unsent matches are ranked for a remap that names them, never for a change alone.
use super::*;
use crate::backend::searchremap;
use std::sync::atomic::Ordering;

const FILES: usize = 1000;
const HEAD: usize = 10;

struct Search {
    root: TestDir,
    lp: Loop,
}

impl Search {
    fn open(name: &str) -> Search {
        let root = TestDir::new(name);
        root.dir("scope");
        for folder in 0..10 {
            root.dir(&format!("scope/d{folder}"));
            for file in 0..FILES / 10 {
                root.file(&format!("scope/d{folder}/alpha{file:03}.txt"), "");
            }
        }
        let mut lp = Loop::open(&root, "alpha", HEAD);
        lp.route(Event::Request(format!(
            r#"{{"c":"searchquery","query":"alpha","gen":2,"count":{HEAD}}}"#
        )));
        lp.ready();
        assert_eq!(
            lp.st.listing.len(),
            HEAD,
            "only the first window is written out"
        );
        lp.said();
        Search { root, lp }
    }

    // How many paths the index has spelled out; every materialised row is one.
    fn spelled(&mut self) -> usize {
        let index = self.lp.session().index.lock().unwrap();
        index.reconstructed.load(Ordering::Relaxed)
    }

    // Every match in rank order as a client scrolling to the end would read it, taken from a second session.
    fn ranked(&self) -> Vec<String> {
        let scope = self.root.join("scope");
        let scope = scope.to_str().unwrap();
        let mut session = Session::open_sync(scope, scope, false);
        let answer = session.query(1, "alpha", usize::MAX).unwrap();
        session.close();
        answer.rows.into_iter().map(|row| row.0).collect()
    }

    fn change(&mut self, count: usize, write: impl FnOnce(&TestDir)) {
        write(&self.root);
        let delta = self.lp.delta();
        self.lp.route(delta);
        self.lp.settle(count);
    }

    fn remove(&mut self, name: &str, count: usize) {
        self.change(count, |root| {
            let gone = root.join("scope").join(name);
            root.assert_contains(&gone);
            std::fs::remove_file(gone).unwrap();
        });
    }

    // The remap's rows and cursor, checked to name exactly the files the client had marked.
    fn remap(&mut self, from: u64, before: &[String], rows: &[usize], cursor: usize) {
        let line = searchremap::answer(&mut self.lp.st, 2, from as usize, rows, cursor);
        assert!(crate::json::field_bool(&line, "ok"), "{line}");
        let now = self.ranked();
        let at = |row: &usize| {
            before
                .get(*row)
                .and_then(|name| now.iter().position(|held| held == name))
        };
        let mut wanted: Vec<usize> = rows.iter().filter_map(at).collect();
        wanted.sort_unstable();
        assert_eq!(crate::json::field_usize_array(&line, "rows"), wanted);
        assert_eq!(crate::json::field_usize(&line, "cursor"), at(&cursor));
    }
}

#[test]
fn search_one_change_writes_out_only_the_window_and_its_folder() {
    let mut search = Search::open("remap-count");
    let before = search.spelled();
    search.change(FILES + 1, |root| {
        root.file("scope/d3/alpha-new.txt", "");
    });
    let spelled = search.spelled() - before;
    assert!(
        spelled < 100,
        "one new file spelled out {spelled} of {FILES} matches"
    );
    let from = search.lp.st.generation - 1;
    let before = search.spelled();
    let line = searchremap::answer(&mut search.lp.st, 2, from as usize, &[0, 3], 1);
    assert!(crate::json::field_bool(&line, "ok"), "{line}");
    let spelled = search.spelled() - before;
    assert!(
        spelled < 400,
        "a remap inside the window spelled out {spelled} matches"
    );
    search.lp.close();
}

#[test]
fn search_event_without_a_change_writes_out_nothing_and_keeps_the_remainder() {
    let mut search = Search::open("remap-idle");
    let ranked = search.ranked();
    let before = search.spelled();
    search.lp.route(Event::SearchHeld);
    search.lp.ready();
    assert_eq!(
        search.spelled(),
        before,
        "a hold that expired changes no row"
    );
    assert_eq!(
        search.lp.st.window_start(usize::MAX),
        FILES,
        "the whole count stays reachable"
    );
    assert!(crate::backend::run::extend_search_listing(
        &mut search.lp.st,
        700
    ));
    let shown: Vec<String> = (0..700)
        .map(|row| search.lp.st.listing.name(row).to_string())
        .collect();
    assert_eq!(
        shown,
        ranked[..700],
        "a scroll after it reads the same order"
    );
    search.lp.close();
}

#[test]
fn search_remap_names_the_marked_files_past_the_window_after_several_changes() {
    for (name, rows, cursor) in [
        ("remap-near", vec![0, 5, 9], 4),
        ("remap-far", vec![3, 400, 998], 999),
        ("remap-range", (300..620).collect(), 619),
        ("remap-all", (0..FILES).collect(), 0),
        ("remap-past", vec![0, FILES, FILES + 7], FILES + 1),
    ] {
        let mut search = Search::open(name);
        let from = search.lp.st.generation;
        let ranked = search.ranked();
        // The first match, one in the middle and the last go; swap-removal moves other rows into their places.
        for (gone, at) in [0, 400, 999].into_iter().enumerate() {
            search.remove(&ranked[at], FILES - 1 - gone);
        }
        search.change(FILES - 2, |root| {
            root.file("scope/alpha000.txt", "");
        });
        search.remap(from, &ranked, &rows, cursor);
        search.lp.close();
    }
}

#[test]
fn search_remap_follows_no_file_into_a_renamed_folder() {
    let mut search = Search::open("remap-folder");
    let from = search.lp.st.generation;
    let ranked = search.ranked();
    search.change(FILES, |root| {
        std::fs::rename(root.join("scope/d4"), root.join("scope/moved")).unwrap();
    });
    let rows: Vec<usize> = (0..FILES).collect();
    let cursor = ranked
        .iter()
        .position(|name| name.starts_with("d4/"))
        .unwrap();
    search.remap(from, &ranked, &rows, cursor);
    search.lp.close();
}

#[test]
fn search_remap_survives_a_compaction_between_the_change_and_the_ask() {
    let mut search = Search::open("remap-compact");
    let from = search.lp.st.generation;
    let ranked = search.ranked();
    search.remove(&ranked[500], FILES - 1);
    search.lp.session().index.lock().unwrap().retire_all();
    search.remove(&ranked[20], FILES - 2);
    assert_eq!(search.lp.session().index.lock().unwrap().compactions, 1);
    let rows: Vec<usize> = (0..FILES).collect();
    search.remap(from, &ranked, &rows, 500);
    search.lp.close();
}
