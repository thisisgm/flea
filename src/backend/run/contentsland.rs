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
        st.contents.clear();
        for held in st.contents.away.take_held() {
            dispatch_event(held, out, st, services, gate, search_jobs.as_deref_mut());
        }
        if quit {
            return Some(Control::Quit);
        }
    }
    if st.contents.away.reading() {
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
        (services.watch, services.poller),
    ) {
        return Control::Continue;
    }
    finish_request(out, services.ops);
    for held in st.contents.away.take_held() {
        dispatch_event(held, out, st, services, gate, search_jobs.as_deref_mut());
    }
    if replay_requests(out, st, services, gate, &mut search_jobs) {
        return Control::Quit;
    }
    if st.contents.away.closed() && st.contents.away.idle() && !gate.holds() {
        return close_when_idle(search_jobs);
    }
    Control::Continue
}

fn close_when_idle(jobs: Option<&mut crate::backend::searchjobs::Gate>) -> Control {
    match jobs.filter(|jobs| jobs.busy()) {
        Some(jobs) => {
            jobs.close_after_waiting();
            Control::Continue
        }
        None => Control::Quit,
    }
}

fn replay_requests(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) -> bool {
    while !st.contents.away.reading() && !gate.holds() {
        let Some(waiting) = st.contents.away.pop_deferred() else {
            break;
        };
        if requests::handle_with_jobs(&waiting, out, st, services, gate, jobs.as_deref_mut())
            == Control::Quit
        {
            return true;
        }
    }
    if gate.holds() {
        while let Some(rest) = st.contents.away.pop_deferred() {
            gate.defer(rest);
        }
        if st.contents.away.closed() {
            gate.close();
        }
    }
    false
}
