use super::*;

// A burst answers only its newest query, in its own place; a held burst collapses too, as the session a deferred searchopen opens is not visible yet.
pub(super) fn collapse_burst(
    rx: &Receiver<Event>,
    event: Event,
    buffered: &mut VecDeque<Event>,
    session: bool,
    held: bool,
    jobs: &mut crate::backend::searchjobs::Gate,
) -> Option<Event> {
    match event {
        Event::Request(line) if is_search_query_line(&line) && (session || held) => {
            let (now, r#gen) = collapse_query_burst(rx, line, buffered);
            jobs.supersede(r#gen);
            now.map(Event::Request)
        }
        other => Some(other),
    }
}

// Let the client go before waiting on a thread that may still hold the pipes on a dead mount.
pub fn let_go_of_client() {
    use std::os::unix::io::AsRawFd;
    unsafe extern "C" {
        fn dup2(old: i32, new: i32) -> i32;
    }
    let _ = io::stdout().flush();
    if let Ok(null) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")
    {
        for fd in [0, 1] {
            unsafe { dup2(null.as_raw_fd(), fd) };
        }
    }
}

#[cfg(test)]
pub(crate) fn drain(
    out: &mut impl Write,
    st: &mut State,
    ops: &mut Ops,
    flash: &mut flashslot::Ctx,
    rx: &Receiver<Event>,
    pool: &Pool,
    cache: &Cache,
) {
    drain_buffered(out, st, ops, flash, (rx, VecDeque::new()), pool, cache);
}

// A worker inside a child owns a temp file in the shared cache that only its own return publishes or removes; see AGENTS.md "Thumbnail requests".
pub(super) fn drain_buffered(
    out: &mut impl Write,
    st: &mut State,
    ops: &mut Ops,
    flash: &mut flashslot::Ctx,
    (rx, mut buffered): (&Receiver<Event>, VecDeque<Event>),
    pool: &Pool,
    cache: &Cache,
) {
    let now = Instant::now();
    let deadline = now + DRAIN_LIMIT;
    let probe_deadline = (now + flash.probe_drain_limit()).min(deadline);
    // A clean shutdown cancels the slot operation and each detached job, so a cancelled copy removes its partial destination and each Work cleanup runs.
    if let Some(id) = ops.live.running() {
        ops.live.cancel(id);
    }
    ops.detached.cancel_all();
    // A closing window cancels the flash and waits for its flashdone; the worker wipes first unless verify keeps the proven image.
    if let Some(id) = flash.slot.running() {
        flash.slot.cancel(id);
    }
    // A trash batch past its announce has freed the slot but still owes its journal entry, so the drain waits for it too; a journal no request started owes none.
    loop {
        let other_work = !buffered.is_empty()
            || st.peeks_out > 0
            || st.outstanding > 0
            || ops.live.running().is_some()
            || !ops.pending.is_empty()
            || ops
                .journal
                .get()
                .is_some_and(|journal| journal.deferred.is_some())
            || ops.undo.inspecting()
            || !ops.settling.is_empty()
            || !ops.detached.is_empty()
            || flash.slot.running().is_some();
        let waiting_probe = flash.probes_out() > 0 && Instant::now() < probe_deadline;
        if !other_work && !waiting_probe {
            break;
        }
        let wait_until = if other_work { deadline } else { probe_deadline };
        let event = buffered.pop_front().map_or_else(
            || rx.recv_timeout(wait_until.saturating_duration_since(Instant::now())),
            Ok,
        );
        match event {
            Ok(Event::Thumb(d)) => report_done(out, st, pool, d),
            Ok(Event::Op(m)) => report_op(out, ops, m),
            Ok(Event::PeekResult(line)) => {
                st.peeks_out = st.peeks_out.saturating_sub(1);
                say(out, &line);
            }
            Ok(Event::Flash(m)) => flash.report(out, &m),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    if let Some(journal) = ops.journal.get_mut() {
        journal.release_held();
    }
    let thumb_replies: Vec<_> = st
        .thumb_replies
        .iter()
        .filter_map(|weak| weak.upgrade())
        .collect();
    pool.cancel_all();
    // The queue is empty now, so no worker can start a new job and the temps still on disk are exactly the abandoned ones.
    if st.outstanding > 0 {
        sweep_own_temps(&cache.large_dir());
    }
    // corner: a row the deadline cut short is answered empty rather than left unanswered, see AGENTS.md "Thumbnail requests".
    for (_, row) in std::mem::take(&mut st.asked) {
        writeln!(out, "{}", thumbed_line(row, "", 0.0)).ok();
    }
    st.thumb_replies.clear();
    for shared in thumb_replies {
        crate::backend::thumbreq::identity::complete(out, st, &Some(shared), "", 0.0);
    }
    st.thumb_mtimes.clear();
    crate::backend::trashthumb::drain(out, st);
    out.flush().ok();
}

// The walk root's figures, statted through the bound so a dead server answers instead of hanging.
pub(crate) fn search_root_info(base: &Path) -> Result<(u64, bool), FleaError> {
    search_root_held(base, ())
}

// `held` stays with the read itself, so a permit outlives the deadline of a server that says nothing.
fn search_root_held(
    base: &Path,
    held: impl Send + 'static,
) -> Result<(u64, bool), FleaError> {
    let body = flea::mount_table::read().unwrap_or_default();
    let owned = base.to_path_buf();
    let key = owned.clone();
    crate::backend::iomount::call(&key, &body, "search", move || {
        let _held = held;
        (
            crate::backend::fsinfo::dev_of(&owned),
            crate::backend::ops::dir_writable(&owned),
        )
    })
}

// A plain search whose root is known, or the error that starts no walk.
pub(crate) struct SearchRoot {
    path: String,
    query: String,
    hidden: bool,
    info: Result<(u64, bool), FleaError>,
}

// A root on a server is read off the loop, as a window of it is, so a list of another folder passes it.
pub(super) fn ask_search(
    out: &mut impl Write,
    st: &mut State,
    gate: &mut Gate,
    path: String,
    query: String,
    hidden: bool,
) {
    let base = st.base.clone();
    let root = move |info| SearchRoot { path, query, hidden, info };
    match crate::backend::iomount::remote_mount(&base) {
        None => land_search(out, st, root(search_root_info(&base))),
        Some(mount) => gate.read("search", base.clone(), mount, None, move |permit| {
            listwork::Rows::Search(Box::new(root(search_root_held(&base, permit))))
        }),
    }
}

pub(super) fn land_search(out: &mut impl Write, st: &mut State, root: SearchRoot) {
    match root.info {
        // A root that answers nothing starts no walk, so no terminal line can strand it.
        Err(e) => say(out, &error_line(&e)),
        Ok((dev, writable)) => {
            let base = flea::bytename::path_text(&st.base);
            say(out, &listed_line(0, 0.0, 0.0, dev, &base, writable));
            st.search = Some(Search::new(&root.path, &root.query, root.hidden));
            st.search_reported = Instant::now();
        }
    }
}
