use super::*;

// One landing for the inline list and the answered scan: finish, then figures and the poll for a listing that landed.
#[allow(clippy::too_many_arguments)]
pub(in crate::backend::run) fn land<W: Write>(
    out: &mut W,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    watch: &mut Watch,
    fsinfo: &mut FsInfo,
    poller: &crate::backend::watchpoll::Poller,
    mut landed: listwork::Landed,
) {
    // Its figures may be from before a write that landed while it was out.
    if landed.job.own_writes != st.own_writes
        && let Ok(listed) = &mut landed.done.result
    {
        listed.listing.forget_unwatched_stats();
    }
    if let Some(scan) = landed.job.session {
        listwork::finish_session(out, st, tb, pool, watch, landed, scan);
        return;
    }
    // Fresh figures and the poll belong to a listing that landed, never one that failed.
    let path = landed.job.path.clone();
    if listwork::finish(out, st, tb, pool, watch, poller, landed) {
        // After the rows, because a statfs beside gio's own listing slows it on the share.
        fsinfo.list_arrived(&flea::bytename::view(&path), &st.listing);
        // Every open outline folder uses the same remote poll path as its root.
        poller.set(flea::bytename::exact(path));
        poller.set_children(
            st.listing
                .outline_open
                .keys()
                .map(|name| st.base.join(flea::bytename::view(name))),
        );
    }
}

// The listed folder's change line, after an open search session patches that folder's own entries.
pub(crate) fn say_changed(out: &mut impl Write, st: &mut State) {
    let before_epoch = crate::backend::searchremap::session_epoch(st);
    crate::backend::searchremap::freeze(st);
    if let Some(session) = st.search_session.as_mut() {
        session.row_cache.clear();
        let folder = session.folder.clone();
        session.patch_open_dir(&folder);
    }
    if before_epoch.is_some() && crate::backend::searchremap::session_epoch(st) == before_epoch {
        crate::backend::searchremap::unfreeze_if_current(st);
    }
    say(out, &changed_line(&st.base));
}

// Write and flush one answer before the next backend event is handled.
pub(crate) fn say(out: &mut impl Write, line: &str) {
    writeln!(out, "{}", line).ok();
    out.flush().ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::searchsession::Session;
    use crate::backend::testdir::TestDir;
    use std::sync::mpsc::channel;

    fn setup_broad(name: &str) -> (TestDir, State, Tables, Pool, usize) {
        let dir = TestDir::new(name);
        for i in 0..120 {
            dir.file(&format!("needle-{i:03}.txt"), "hello");
        }
        let (events, _rx) = crate::backend::events::channel();
        let scope = dir.path().to_str().unwrap();
        let mut session = Session::open_async(scope, scope, false, events.clone());
        session.join_walk();
        let tb = Tables::load();
        let (results, _done) = channel();
        let pool = Pool::new(
            1,
            results,
            dir.dir(".thumbs-tmp"),
            Arc::clone(&tb.aliases),
            Arc::clone(&tb.thumbs),
        );
        let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
        let answer = session.query(1, "needle", 20).unwrap();
        assert_eq!(answer.total, 120);
        st.search_session = Some(session);
        let mut out = Vec::new();
        emit_session_answer(&mut out, &mut st, &tb, &pool, &answer);
        assert_eq!(st.listing.len(), 20);
        assert_eq!(st.search_session.as_ref().unwrap().pending_rest_count(), 100);
        let token = st.search_session.as_ref().unwrap().watch_token();
        (dir, st, tb, pool, token)
    }

    #[test]
    fn say_changed_then_meta_refresh_preserves_pending_rest_and_total() {
        let (dir, mut st, tb, pool, token) = setup_broad("landing-say-changed-first");
        let target = dir.join("needle-000.txt");
        std::fs::write(&target, "hello world updated").unwrap();

        let mut out = Vec::new();
        say_changed(&mut out, &mut st);
        assert_eq!(
            st.search_session.as_ref().unwrap().pending_rest_count(),
            100,
            "unchanged open-dir patch in say_changed must restore pending_rest"
        );

        let mut refresh_out = Vec::new();
        st.search_session
            .as_ref()
            .unwrap()
            .watch
            .as_ref()
            .unwrap()
            .core
            .flush();
        crate::backend::searchdelta::on_delta(&mut refresh_out, &mut st, &tb, &pool, token);
        let text = String::from_utf8(refresh_out).unwrap();
        assert!(
            text.contains(r#""n":120"#),
            "meta refresh after say_changed must keep total=120: {text}"
        );
        assert!(extend_search_listing(&mut st, usize::MAX));
        assert_eq!(st.listing.len(), 120);
    }

    #[test]
    fn meta_refresh_then_say_changed_preserves_pending_rest_and_remap() {
        let (dir, mut st, tb, pool, token) = setup_broad("landing-meta-first");
        let stamp_before = st.generation as usize;
        let target = dir.join("needle-000.txt");
        std::fs::write(&target, "meta write 1").unwrap();
        st.search_session
            .as_ref()
            .unwrap()
            .watch
            .as_ref()
            .unwrap()
            .core
            .flush();

        let mut out = Vec::new();
        assert!(crate::backend::searchdelta::try_meta_delta(
            &mut out, &mut st, &tb, &pool, token
        ));
        assert!(st.generation as usize > stamp_before);

        // Open-folder watcher fires after the metadata refresh and before searchremap.
        let mut changed_out = Vec::new();
        say_changed(&mut changed_out, &mut st);
        assert_eq!(
            st.search_session.as_ref().unwrap().pending_rest_count(),
            100,
            "say_changed after meta refresh must demote promoted snapshot back to live"
        );

        // A second metadata refresh still counts all 120 rows, paging reaches 120, and remap works.
        std::fs::write(&target, "meta write 2").unwrap();
        st.search_session
            .as_ref()
            .unwrap()
            .watch
            .as_ref()
            .unwrap()
            .core
            .flush();
        let mut out2 = Vec::new();
        assert!(crate::backend::searchdelta::try_meta_delta(
            &mut out2, &mut st, &tb, &pool, token
        ));
        let text2 = String::from_utf8(out2).unwrap();
        assert!(
            text2.contains(r#""n":120"#),
            "second meta refresh must still report n=120: {text2}"
        );
        assert!(extend_search_listing(&mut st, usize::MAX));
        assert_eq!(st.listing.len(), 120);
        let remap = crate::backend::searchremap::answer(&mut st, 1, stamp_before, &[0, 99], 99);
        assert!(
            crate::json::field_bool(&remap, "ok"),
            "remap from pre-refresh stamp must succeed: {remap}"
        );
        assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![0, 99]);
    }

    #[test]
    fn meta_refresh_then_non_mutating_op_and_walked_preserve_all_500_rows() {
        let dir = TestDir::new("landing-op-walked-500");
        for i in 0..500 {
            dir.file(&format!("needle-{i:03}.txt"), "v1");
        }
        let tb = Tables::load();
        let (tx, _rx) = crate::backend::events::channel::<Event>();
        let mut st = State::new(crate::backend::dirsizeworker::Worker::new(tx.clone()));
        let (thumbs_tx, _thumbs_rx) = channel();
        let pool = Pool::new(
            1,
            thumbs_tx,
            dir.dir(".thumbs-tmp"),
            Arc::clone(&tb.aliases),
            Arc::clone(&tb.thumbs),
        );
        let cache = Cache::at(dir.join(".thumbs-tmp"));
        let (ops_tx, _ops_rx) = channel();
        let mut ops = Ops::new(ops_tx);
        let (flash_tx, _flash_rx) = channel();
        let mut flash = flashslot::Ctx::new(flash_tx);
        let (mut watch, mut peeks) = (Watch::start(tx.clone()), PeekWatch::start(tx.clone()));
        let (mut fsinfo, poller) = (
            FsInfo::new(tx.clone()),
            crate::backend::watchpoll::Poller::new(tx.clone()),
        );
        let mut gate = Gate::new(tx.clone());

        let scope = dir.path().to_str().unwrap();
        let mut session = Session::open_async(scope, scope, false, tx.clone());
        session.join_walk();
        let answer = session.query(1, "needle", 50).unwrap();
        st.search_session = Some(session);
        let mut out = Vec::new();
        emit_session_answer(&mut out, &mut st, &tb, &pool, &answer);
        let g1 = st.generation as usize;
        let token = st.search_session.as_ref().unwrap().watch_token();
        assert_eq!(st.listing.len(), 50);
        assert_eq!(st.search_session.as_ref().unwrap().pending_rest_count(), 450);

        // 1. Metadata refresh bumps G1 -> G2 with RestSource::Live.
        std::fs::write(dir.join("needle-000.txt"), "v2-meta").unwrap();
        st.search_session
            .as_ref()
            .unwrap()
            .watch
            .as_ref()
            .unwrap()
            .core
            .flush();
        out.clear();
        assert!(crate::backend::searchdelta::try_meta_delta(
            &mut out, &mut st, &tb, &pool, token
        ));
        assert!(st.generation as usize > g1);

        // 2. Non-mutating Event::Op variants: Progress, SetTagsDone, and an out-of-scope Duplicated write.
        let outside = TestDir::new("landing-op-outside");
        let outside_file = outside.file("elsewhere.txt", "x");
        let op_events = [
            Event::Op(OpMsg::Progress {
                id: 1,
                index: 0,
                name: "copy.bin".into(),
                bytes: 64,
                total: 128,
                scanned: 128,
            }),
            Event::Op(OpMsg::SetTagsDone {
                id: 2,
                result: Ok(crate::backend::tagsreq::TagOutcome::Done { ok: 0, steps: Vec::new(), op: "add", skipped: Vec::new() }),
            }),
            Event::Op(OpMsg::Duplicated {
                ok: true,
                path: outside_file.to_string_lossy().into_owned(),
                err: String::new(),
                entry: crate::backend::undo::Entry {
                    op: "duplicate".into(),
                    steps: Vec::new(),
                },
            }),
        ];
        for ev in op_events {
            out.clear();
            let _ = dispatch(
                ev, &mut out, &mut st, &tb, &pool, &cache, &mut ops, &mut flash, &mut watch,
                &mut peeks, &mut fsinfo, &poller, &tx, &mut gate,
            );
            assert_eq!(
                st.search_session.as_ref().unwrap().pending_rest_count(),
                450,
                "non-mutating Event::Op must preserve all 450 pending_rest rows"
            );
        }

        // 3. No-op on_search_walked (walk already finished) must also preserve all 450 pending_rest rows.
        out.clear();
        on_search_walked(&mut out, &mut st, &tb, &pool);
        assert_eq!(
            st.search_session.as_ref().unwrap().pending_rest_count(),
            450,
            "no-op on_search_walked must preserve all 450 pending_rest rows"
        );

        // 4. searchremap(from: G1) and full scroll preserve all 500 rows with zero truncation.
        let remap = crate::backend::searchremap::answer(&mut st, 1, g1, &[0, 499], 499);
        assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
        assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![0, 499]);
        assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(499));
        let _ = extend_search_listing(&mut st, usize::MAX);
        assert_eq!(st.listing.len(), 500);
    }
}
