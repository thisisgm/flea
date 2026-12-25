//! A remote folder's sort or window back from its worker, and what waited for it.
use super::*;

// What can change the rows a read out was asked over, or speaks of their folder, waits for its answer.
pub(super) fn follows(event: &Event) -> bool {
    matches!(
        event,
        Event::Contents(_)
            | Event::FsInfo(_)
            | Event::Changed(_)
            | Event::Vanished(_)
            | Event::Unmounted(_)
            | Event::Gone(_)
            | Event::PollChanged(_)
            | Event::SearchWalked
            | Event::SearchDelta(_)
            | Event::SearchHeld
            | Event::SearchRefresh
    )
}

// A remote sort or window answered: its lines go out where the loop's own read would have put them.
pub(super) fn land(
    landing: listwork::Landing,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    mut search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    match gate.landed(landing) {
        Some(listwork::Rows::Sort(done)) => {
            sort_request::land(out, st, services.tb, services.pool, gate, *done)
        }
        Some(listwork::Rows::Window(done)) => {
            windowreq::away::land(out, st, services.tb, services.pool, done)
        }
        Some(listwork::Rows::Failed { error, picker }) => {
            let out = &mut listwork::requestgen::Writer::new(out, picker);
            say(out, &error_line(&error));
        }
        None => return Control::Continue,
    }
    // A sort's own first rows are out now, and everything else still waits for them.
    if gate.holds() {
        return Control::Continue;
    }
    finish_request(out, services.ops);
    for held in gate.take_held() {
        dispatch_event(held, out, st, services, gate, search_jobs.as_deref_mut());
    }
    resume(out, st, services, gate, search_jobs)
}

// A session walk landed; the execution gate answers it when the loop has one.
pub(super) fn walked(
    out: &mut impl Write,
    st: &mut State,
    services: &Services<'_>,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) {
    let Some(jobs) = jobs else {
        return on_search_walked(out, st, services.tb, services.pool);
    };
    jobs.route(
        Event::SearchWalked,
        st,
        out,
        services.tb,
        services.pool,
        services.loop_tx,
        &mut VecDeque::new(),
        false,
    );
}

// The gate is free again: the descriptors and requests that waited go through, then a closed stdin leaves.
pub(super) fn resume(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    mut search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    gate.release_late()
        .into_iter()
        .for_each(|late| services.watch.abandon_wd(late)); // judged against the watch that landed
    if replay_requests(out, st, services, gate, &mut search_jobs) {
        return Control::Quit;
    }
    // stdin closed while the read was out: it was answered first, so now leave.
    if gate.closed() && st.contents.away.reading() {
        st.contents.away.close();
    } else if gate.closed() && gate.idle() {
        if let Some(jobs) = search_jobs.filter(|jobs| jobs.busy()) {
            jobs.close_after_waiting();
        } else {
            return Control::Quit;
        }
    }
    Control::Continue
}
