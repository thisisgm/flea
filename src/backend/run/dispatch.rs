use super::*;

// One event against everything the loop owns, so a test drives the arms the loop runs; Quit ends the loop.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(in crate::backend::run) fn dispatch<W: Write>(
    event: Event,
    out: &mut W,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    cache: &Cache,
    ops: &mut Ops,
    flash: &mut flashslot::Ctx,
    watch: &mut Watch,
    peeks: &mut PeekWatch,
    fsinfo: &mut FsInfo,
    poller: &crate::backend::watchpoll::Poller,
    loop_tx: &Sender<Event>,
    gate: &mut Gate,
) -> Control {
    dispatch_inner(
        event, out, st, tb, pool, cache, ops, flash, watch, peeks, fsinfo, poller, loop_tx, gate,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(super) fn dispatch_inner<W: Write>(
    event: Event,
    out: &mut W,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    cache: &Cache,
    ops: &mut Ops,
    flash: &mut flashslot::Ctx,
    watch: &mut Watch,
    peeks: &mut PeekWatch,
    fsinfo: &mut FsInfo,
    poller: &crate::backend::watchpoll::Poller,
    loop_tx: &Sender<Event>,
    gate: &mut Gate,
    jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    let mut services = Services {
        tb,
        pool,
        cache,
        ops,
        flash,
        watch,
        peeks,
        fsinfo,
        poller,
        loop_tx,
    };
    dispatch_event(event, out, st, &mut services, gate, jobs)
}

#[path = "rowsland.rs"]
mod rowsland;
#[path = "contentsland.rs"]
mod contentsland;
use rowsland::{close_or_quit, replay_requests};

pub(super) fn dispatch_event(
    event: Event,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    mut search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    if gate.reading() && rowsland::follows(&event) {
        gate.hold(event);
        return Control::Continue;
    }
    if st.contents.away.reading() && rowsland::follows(&event) {
        st.contents.away.hold(event);
        return Control::Continue;
    }
    let event = if gate.holds() || st.contents.away.reading() {
        event
    } else if let Some(event) = services.ops.undo.hold_event(event, st) {
        event
    } else {
        return Control::Continue;
    };
    match event {
        Event::Contents(done) => crate::backend::contentsreq::done(
            out,
            st,
            services.tb,
            services.pool,
            services.loop_tx,
            done,
            (services.watch, services.poller),
        ),
        Event::ContentsRows(landing) => {
            return contentsland::land(*landing, out, st, services, gate, search_jobs);
        }
        Event::Request(line) => {
            if gate.holds() && listwork::limit::is_quit(&line) {
                gate.defer(line);
                gate.arm_quit();
                return Control::Continue;
            }
            // While an undo runs, read queues such a write on the undo, which a scan given up on quit never drops.
            if crate::backend::nearby::is_request(&line) || (gate.holds() && gate.can_bypass(&line)) {
                return requests::read(&line, out, st, services, gate);
            }
            // A list for another folder takes the place of a plain list scan still out, after the requests that waited replay against the listing still current.
            while gate.holds() && let Some(path) = listwork::list_path(&line) {
                let rows = gate.let_go_rows(&path, &st.base);
                if !rows && !gate.let_go(&path) {
                    break;
                }
                let quit = replay_requests(out, st, services, gate, &mut search_jobs);
                gate.release_late()
                    .into_iter()
                    .for_each(|late| services.watch.abandon_wd(late)); // a local list answers inline, with no Event::List to release them
                // The list ends these searches anyway, and answering one here would stat the folder being left.
                // A request that waits for an undo still reads its rows from them, so they stay until it has run.
                if rows && !services.ops.undo.rows_waiting() {
                    close_search_session(st);
                    st.contents.clear();
                }
                for held in gate.take_held() {
                    dispatch_event(held, out, st, services, gate, search_jobs.as_deref_mut());
                }
                if quit {
                    return Control::Quit;
                }
            }
            // A scan is out, so a later request cannot be answered against a listing it will replace.
            if gate.holds() {
                gate.defer(line);
                return Control::Continue;
            }
            if let Some(ctrl) =
                contentsland::let_go_or_defer(&line, out, st, services, gate, &mut search_jobs)
            {
                return ctrl;
            }
            return requests::handle_with_jobs(
                &line,
                out,
                st,
                services,
                gate,
                search_jobs.as_deref_mut(),
            );
        }
        Event::QuitScan => {
            if gate.holds() && !gate.quit_lets_write_land() {
                gate.abandon();
                return close_or_quit(st, gate, services, search_jobs);
            }
        }
        // The scan answered: it becomes the listing, then every request that waited replays in order.
        Event::List(done) => {
            if let Some(job) = gate.take() {
                land(
                    out,
                    st,
                    services.tb,
                    services.pool,
                    services.watch,
                    services.fsinfo,
                    services.poller,
                    listwork::Landed { job, done },
                );
                // A change or an unmount seen during the scan is answered only if it was in the directory that became current.
                if gate
                    .take_changes()
                    .iter()
                    .any(|&wd| services.watch.is_current(wd))
                {
                    say_changed(out, st);
                }
                gate.take_unmounts()
                    .into_iter()
                    .for_each(|wd| leave_mount(out, &st.base, services.watch, services.poller, wd));
                // A poll or a probe seen during the scan is judged against the folder that landed.
                for held in gate.take_held() {
                    dispatch_event(held, out, st, services, gate, search_jobs.as_deref_mut());
                }
                // An empty query's landing carries no scored rows and follows its folder answer immediately.
                let empty = st.search_session.as_ref().is_some_and(|session| {
                    session.held.is_none()
                        && session
                            .standing
                            .as_ref()
                            .is_some_and(|(_, query, _)| query.is_empty())
                });
                if empty {
                    on_search_walked(out, st, services.tb, services.pool);
                } else {
                    rowsland::walked(out, st, services, &mut search_jobs);
                }
            }
            return rowsland::resume(out, st, services, gate, search_jobs);
        }
        Event::Rows(landing) => return rowsland::land(*landing, out, st, services, gate, search_jobs),
        Event::Git(line) => say(out, &line),
        Event::Thumb(d) => report_done(out, st, services.pool, d),
        Event::Nearby { ticket, line } => {
            if st.nearby.accept(ticket) {
                say(out, &line)
            }
        }
        Event::Flash(m) => services.flash.report(out, &m),
        Event::DirSize(d) => report_dirsize(out, st, d),
        // A slow mount's figures, printed only for the directory on screen now.
        Event::FsInfo(d) if gate.holds() => gate.hold(Event::FsInfo(d)),
        Event::FsInfo(d) => {
            if let Some(info) = services.fsinfo.finish(d, &st.base) {
                say(
                    out,
                    &fsinfo_line(
                        &info,
                        &flea::bytename::path_text(&st.base),
                        crate::backend::fsinforeq::slow_class(&st.base),
                        services.fsinfo.tagable_shown(&st.base),
                        false,
                    ),
                );
            }
        }
        // The open folder itself went or moved: the follower decides by its path, off the loop; an expanded child's re-lists.
        Event::Vanished(wd) if services.watch.is_open_folder(wd) => services.watch.ancestry.check(),
        Event::Gone(gone) if gate.holds() => gate.hold(Event::Gone(gone)),
        Event::Gone(gone) => {
            crate::backend::unmount::leave_gone(out, st, services.watch, services.poller, gone)
        }
        // The one line no client asked for, and only ever for the directory being listed now.
        Event::Changed(wd) | Event::Vanished(wd) => {
            #[cfg(test)]
            crate::backend::renametiming::mark("watch_begin");
            // The current descriptor is unknown while a scan is out, so the burst waits for the scan's answer.
            if gate.holds() {
                gate.note_change(wd);
            } else if services.watch.is_current(wd) {
                say_changed(out, st);
            }
            #[cfg(test)]
            crate::backend::renametiming::mark("watch_end");
        }
        // The open mount went away; while a scan is out the current descriptor is unknown, so it waits for the scan's answer.
        Event::Unmounted(wd) => {
            if gate.holds() {
                gate.note_unmount(wd)
            } else {
                leave_mount(out, &st.base, services.watch, services.poller, wd)
            }
        }
        // A network folder's mtime moved, which inotify never delivers; only the open path counts, and while a scan is out it waits for the scan's answer.
        Event::PollChanged(path) if gate.holds() => gate.hold(Event::PollChanged(path)),
        Event::PollChanged(path) => {
            if crate::backend::outline::watched(&st.listing, &st.base, &path) {
                st.listing.forget_unwatched_stats();
                say(out, &changed_line(&st.base));
            }
        }
        Event::RowsRecovered(notice) if gate.holds() => gate.hold(Event::RowsRecovered(notice)),
        Event::RowsRecovered(notice) => {
            if notice.claim(st.listing.row_recovery.get()) {
                st.listing.forget_unwatched_stats();
                say(out, &changed_line(&st.base));
            }
        }
        // A column's directory changed: the line the listed folder gets, for a path the pane is not on.
        Event::PeekArmed(wd, path) => services.peeks.register(wd, path),
        Event::PeekResult(line) => {
            st.peeks_out = st.peeks_out.saturating_sub(1);
            say(out, &line);
        }
        Event::PeekChanged(wd) => {
            if let Some(path) = services.peeks.path_of(wd) {
                say(out, &changed_line(path))
            }
        }
        Event::PeekGone(wd) => services.peeks.forget(wd),
        // A late list worker's descriptor goes unless a re-list aliased it onto the live services.watch, which a scan still out may not have committed yet.
        Event::AbandonWatch(wd) => gate
            .park_late(wd)
            .into_iter()
            .for_each(|late| services.watch.abandon_wd(late)),
        Event::Op(m) => {
            let write_paths = op_write_paths(&m);
            let before_epoch = crate::backend::searchremap::session_epoch(st);
            let before_gen = st.generation;
            if !write_paths.is_empty() || wrote_unnamed(&m) {
                note_own_write(st);
            }
            if !write_paths.is_empty() {
                crate::backend::searchremap::freeze(st);
            }
            #[cfg(test)]
            if matches!(&m, crate::backend::opsreq::OpMsg::RenameDone { .. }) {
                crate::backend::renametiming::mark("patch_begin");
            }
            if let Some(session) = st.search_session.as_mut() {
                // An own write under the scope patches the index, and a due batch re-runs the standing query.
                session.row_cache.clear();
                let patched = session.patch_after_writes(&write_paths);
                // A late or redone tag write changes names only: the cache swaps them, and the landing re-runs the query.
                session.note_tags_written(&op_tag_paths(&m));
                if patched && session.batch_due() {
                    let _ = services.loop_tx.send(Event::SearchRefresh);
                }
            }
            if !write_paths.is_empty()
                && st.generation == before_gen
                && before_epoch.is_some()
                && crate::backend::searchremap::session_epoch(st) == before_epoch
            {
                crate::backend::searchremap::unfreeze_if_current(st);
            }
            #[cfg(test)]
            if matches!(&m, crate::backend::opsreq::OpMsg::RenameDone { .. }) {
                crate::backend::renametiming::mark("patch_end");
            }
            report_op(out, services.ops, m);
            // An undo, a write on a server or an inspection there ended, so what waited for it is asked again.
            if services.ops.undo.take_freed() {
                if requests::replay_undo_queued(out, st, services, gate, &mut search_jobs) {
                    return Control::Quit;
                }
                requests::replay_undo_held_events(out, st, services, gate, &mut search_jobs);
                if services.ops.undo.closed() && !services.ops.undo.running() {
                    return close_or_quit(st, gate, services, search_jobs);
                }
            }
        }
        // A session walk landed; the standing query is re-run once when it is still the newest.
        Event::SearchWalked => {
            // A scan out with a session open is that session's folder answer, so the landing announces the walk.
            if !gate.holds() {
                rowsland::walked(out, st, services, &mut search_jobs);
            }
        }
        Event::SearchHeld => {
            crate::backend::searchhold::on_search_held(out, st, services.tb, services.pool)
        }
        Event::SearchDelta(token) if gate.holds() => gate.hold(Event::SearchDelta(token)),
        // A delta replayed from the listing gate enters the execution gate at once, so the requests replayed after it queue behind it.
        Event::SearchDelta(token) => route_delta(
            search_jobs,
            token,
            st,
            out,
            services.tb,
            services.pool,
            services.loop_tx,
        ),
        Event::SearchRefresh if gate.holds() => gate.hold(Event::SearchRefresh),
        Event::SearchRefresh => crate::backend::searchjobs::route_refresh(
            search_jobs,
            st,
            out,
            services.tb,
            services.pool,
            services.loop_tx,
        ),
        Event::SearchReady => {}
        Event::ReadError(e) => {
            st.nearby.close();
            // The framing cannot be trusted past a decode failure, so this reports at once and the reader reads no further.
            writeln!(out, "{}", error_line(&e)).ok();
            out.flush().ok();
            // The requests read before the failure are sound, so a scan, read, undo, or search still out finishes first.
            return close_or_quit(st, gate, services, search_jobs);
        }
        // A scan, read, undo, or search still out finishes before the process leaves, so no client loses its work.
        Event::Closed => {
            st.nearby.close();
            return close_or_quit(st, gate, services, search_jobs);
        }
    }
    Control::Continue
}
