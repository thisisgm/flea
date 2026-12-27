//! Remote contents row reads back from their worker, and what waited behind them.
use super::*;

pub(super) fn let_go_or_defer(
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    search_jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) -> Option<Control> {
    while st.contents.away.reading() && st.contents.away.let_go(line) {
        let quit = replay_requests(out, st, services, gate, search_jobs);
        if !services.ops.undo.rows_waiting() {
            st.contents.clear();
        }
        release_held(out, st, services, gate, search_jobs);
        if quit {
            return Some(Control::Quit);
        }
    }
    if st.contents.away.reading() {
        if listwork::limit::is_quit(line) {
            gate.leave();
        }
        st.contents.away.defer(line.to_owned());
        return Some(Control::Continue);
    }
    if gate.holds() {
        gate.defer(line.to_owned());
        return Some(Control::Continue);
    }
    None
}

pub(super) fn land(
    landing: crate::backend::contentsreq::Landing,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    mut search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    if !crate::backend::contentsreq::land(
        landing,
        out,
        st,
        services.tb,
        services.pool,
        services.loop_tx,
        (services.watch, services.poller),
    ) {
        return Control::Continue;
    }
    watch_events::contents_finished(out, st, services);
    finish_request(out, services.ops);
    for held in st.contents.away.take_held() {
        dispatch_event(held, out, st, services, gate, search_jobs.as_deref_mut());
    }
    if replay_requests(out, st, services, gate, &mut search_jobs)
        || requests::replay_undo_queued(out, st, services, gate, &mut search_jobs)
    {
        return Control::Quit;
    }
    // What stayed held for the rows those requests named goes on now.
    release_held(out, st, services, gate, &mut search_jobs);
    requests::replay_undo_held_events(out, st, services, gate, &mut search_jobs);
    if (st.contents.away.closed() || services.ops.undo.closed()) && st.contents.away.idle() {
        return close_or_quit(st, gate, services, search_jobs);
    }
    Control::Continue
}

fn release_held(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    search_jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) {
    if st.contents.away.reading() {
        return;
    }
    for held in st.contents.away.take_held() {
        if gate.holds() {
            gate.hold(held);
            continue;
        }
        if st.contents.away.reading() && rowsland::follows(&held) {
            st.contents.away.hold(held);
            continue;
        }
        requests::replay_event(held, out, st, services, gate, search_jobs);
    }
}

fn replay_requests(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) -> bool {
    if st.contents.away.reading() {
        return false;
    }
    let waiting = st.contents.away.take_deferred();
    if requests::replay_waiting(waiting, out, st, services, gate, jobs) {
        return true;
    }
    if gate.holds() && st.contents.away.closed() {
        gate.close();
    }
    false
}
