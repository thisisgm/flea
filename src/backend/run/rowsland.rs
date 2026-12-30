//! A remote folder's sort or window back from its worker, and what waited for it.
use super::*;

// What can change the rows a read out was asked over, or speaks of their folder, waits for its answer.
pub(super) fn follows(event: &Event) -> bool {
    matches!(
        event,
        Event::Contents(_)
            | Event::FsInfo(_)
            | Event::Changed(_)
            | Event::HiddenChanged(_)
            | Event::WatchOverflow
            | Event::Vanished(_)
            | Event::Unmounted(_)
            | Event::Gone(_)
            | Event::PollChanged(_)
            | Event::RowsRecovered(_)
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
        Some(listwork::Rows::Paths(done)) => {
            listpaths::land(out, st, services.pool, services.tb, *done)
        }
        Some(listwork::Rows::Search(root)) => drain::land_search(out, st, *root),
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
    if replay_requests(out, st, services, gate, &mut search_jobs)
        || requests::replay_undo_queued(out, st, services, gate, &mut search_jobs)
    {
        return Control::Quit;
    }
    // What stayed held for the rows those requests named goes on now.
    if !gate.holds() {
        for held in gate.take_held() {
            if st.contents.away.reading() && follows(&held) {
                st.contents.away.hold(held);
                continue;
            }
            requests::replay_event(held, out, st, services, gate, &mut search_jobs);
        }
    }
    requests::replay_undo_held_events(out, st, services, gate, &mut search_jobs);
    // stdin closed while a scan, a read or an undo was out: wait for any active worker, then leave.
    if (gate.closed() || services.ops.undo.closed()) && gate.idle() {
        return close_or_quit(st, gate, services, search_jobs);
    }
    Control::Continue
}

// Listing-gate replays enter the same execution gate as requests read by the main loop.
pub(super) fn replay_requests(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) -> bool {
    listwork::replay(gate, |waiting, gate| {
        // Contents that landed while the listing gate held may be reading rows by now, so the rest waits for those.
        if st.contents.away.reading() {
            st.contents.away.defer(waiting.to_owned());
            return false;
        }
        requests::handle_with_jobs(waiting, out, st, services, gate, jobs.as_deref_mut())
            == Control::Quit
    })
}

pub(super) fn close_or_quit(
    st: &mut State,
    gate: &mut Gate,
    services: &mut Services<'_>,
    search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    if gate.holds() {
        gate.close();
    } else if st.contents.away.reading() {
        st.contents.away.close();
    } else if services.ops.undo.running() || services.ops.undo.waiting() {
        services.ops.undo.close();
    } else if let Some(jobs) = search_jobs.filter(|jobs| jobs.busy()) {
        jobs.close_after_waiting();
    } else {
        return Control::Quit;
    }
    Control::Continue
}
