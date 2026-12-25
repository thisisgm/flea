use super::*;
use crate::backend::opsdispatch::undowork;

#[path = "replay.rs"]
mod replay;
pub(super) use replay::{replay_event, replay_undo_held_events, replay_undo_queued, replay_waiting};

// Main-loop entry: check undo deferral before search_jobs.route so nonempty searchquery cannot race undo.
#[allow(clippy::too_many_arguments)]
pub(super) fn route_main_event(
    event: Event,
    st: &mut State,
    out: &mut impl Write,
    services: &mut Services<'_>,
    gate: &mut Gate,
    search_jobs: &mut crate::backend::searchjobs::Gate,
    buffered: &mut VecDeque<Event>,
) -> Option<Event> {
    let event = if gate.holds() || st.contents.away.reading() || search_jobs.busy() || !services.ops.undo.holding() {
        event
    } else if let Event::Request(line) = &event {
        if waits_for_undo(line, st, services, gate) {
            return None;
        }
        event
    } else {
        services.ops.undo.hold_event(event, st)?
    };
    search_jobs.route(
        event,
        st,
        out,
        services.tb,
        services.pool,
        services.loop_tx,
        buffered,
        gate.holds() || st.contents.away.reading(),
    )
}

// True when an undo out, or a write on a server, kept the line. A quit it kept no longer waits in the gate, so the gate is told to time later scans.
fn waits_for_undo(line: &str, st: &State, services: &mut Services<'_>, gate: &mut Gate) -> bool {
    let waits = services.ops.undo.holding()
        && undowork::defer_if_needed(services.ops, &parse_request(line), line, st);
    if waits && listwork::limit::is_quit(line) {
        gate.leave();
    }
    waits
}

pub(super) fn handle_with_jobs(
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
    // Asked before the search gate, which would answer a live query against files the undo is moving.
    if waits_for_undo(line, st, services, gate) {
        return Control::Continue;
    }
    if let Some(jobs) = search_jobs {
        let mut buffered = VecDeque::new();
        if jobs
            .route(
                Event::Request(line.to_string()),
                st,
                out,
                services.tb,
                services.pool,
                services.loop_tx,
                &mut buffered,
                gate.holds() || st.contents.away.reading(),
            )
            .is_none()
        {
            return Control::Continue;
        }
    }
    read(line, out, st, services, gate)
}

#[cfg(test)]
pub(super) fn handle_line(
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    context: RequestContext<'_>,
) -> Control {
    let RequestContext {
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
        gate,
    } = context;
    read(
        line,
        out,
        st,
        &mut Services {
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
        },
        gate,
    )
}

pub(super) fn read(
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
) -> Control {
    // Rows read from a numbering this listing has already replaced name other files, so they are refused.
    if let Some(refused) = crate::backend::rowguard::refusal(line, st.generation) {
        say(out, &refused);
        return Control::Continue;
    }
    let request = parse_request(line);
    if undowork::defer_if_needed(services.ops, &request, line, st) {
        return Control::Continue;
    }
    if crate::backend::contentsreq::intercept(line, &request, out, st, services.tb, services.pool, services.loop_tx) {
        return Control::Continue;
    }
    // A session answer adopts only its first window, so rows past the head join the listing before any arm reads them.
    extend_search_listing(st, rows_needed(&request));
    route(request, line, out, st, services, gate)
}

fn route(
    request: Request,
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
) -> Control {
    let Services {
        tb, ops, loop_tx, ..
    } = services;
    match request {
        Request::SearchRemap {
            r#gen,
            from,
            rows,
            cursor,
        } => say(
            out,
            &crate::backend::searchremap::answer(st, r#gen, from, &rows, cursor),
        ),
        Request::Nearby { op, id } => say(out, &st.nearby.request(&op, id, loop_tx.clone())),
        Request::NetworkAddress { address, id } => {
            say(out, &crate::backend::networkaddress::answer(id, &address))
        }
        Request::Git { line } => st
            .git
            .get_or_insert_with(|| crate::backend::gitreq::Worker::new(loop_tx.clone()))
            .request(line),
        Request::Plugins { line } => crate::backend::plugins::request(line, ops.tx.clone()),
        Request::Permissions { line } => crate::backend::permissions::work::handle(out, ops, &line),
        Request::Picker { line } => {
            let replies = ops.tx.clone();
            ops.picker
                .get_or_insert_with(|| crate::backend::picker::Picker::new(replies))
                .request(line);
        }
        Request::MenuAction { line, rows } => {
            if matches!(
                crate::json::field_str(&line, "op").as_deref(),
                Some("tagstates" | "settags")
            ) {
                let changed = crate::backend::tagsreq::menu(out, ops, st, &line);
                note_tag_writes(st, &changed);
                return Control::Continue;
            }
            let explicit = crate::json::field_str_array(&line, "paths");
            let from_rows = explicit.is_empty();
            let paths = resolve_rows(explicit, &rows, &st.base, &st.listing);
            let listed_dev = st
                .listing
                .base_ino
                .map(|_| st.listing.base_dev)
                .filter(|&d| d != 0);
            let use_gio = crate::json::field_str(&line, "op").as_deref() == Some("snapshot")
                && listed_dev.is_some()
                && !st.listing.gio_meta.is_empty()
                && crate::backend::gvfslist::is_gvfs(&st.base);
            let items = if !use_gio {
                Vec::new()
            } else if from_rows {
                rows.iter()
                    .filter(|&&r| r < st.listing.len())
                    .map(|&r| st.listing.gio_for(r).copied())
                    .collect()
            } else {
                st.listing.gio_for_paths(&st.base, &paths)
            };
            let (cursor, cursor_meta) = match crate::json::field_str(&line, "cursorPath") {
                Some(path) => {
                    let meta = use_gio
                        .then(|| {
                            st.listing
                                .index_of(&st.base, std::path::Path::new(&path))
                                .and_then(|i| st.listing.gio_for(i).copied())
                        })
                        .flatten();
                    (Some(path), meta)
                }
                None => match crate::json::field_usize(&line, "cursor") {
                    Some(index) => {
                        let path = resolve_rows(Vec::new(), &[index], &st.base, &st.listing)
                            .into_iter()
                            .next()
                            .unwrap_or_default();
                        let meta = use_gio
                            .then(|| st.listing.gio_for(index).copied())
                            .flatten();
                        (Some(path), meta)
                    }
                    None => (None, None),
                },
            };
            let listed = crate::backend::menu_actions::Listed {
                dev: use_gio.then_some(listed_dev).flatten(),
                items,
                cursor: cursor_meta,
            };
            crate::backend::opsdispatch::request_menu_action_listed(
                out, ops, line, paths, cursor, listed,
            );
        }
        // Directive 71: a CLI run of a second or more, so it answers on its own thread.
        Request::Rclone { line } => crate::backend::rclone::request(out, ops, &line),
        Request::Jobs { line } => {
            let reached = crate::backend::jobevents::request(out, ops, &line);
            patch_session_paths(st, reached.dirs);
            note_tag_writes(st, &reached.tags);
        }
        Request::Actions { line } => {
            crate::backend::actions::request(line, Arc::clone(&tb.mime), ops.tx.clone())
        }
        Request::LocalSend {
            op,
            peer,
            address,
            paths,
            id,
        } => {
            crate::backend::localsend::request(out, ops, op, peer, address, paths, id);
        }
        Request::TrashBrowse { line } => {
            crate::backend::trashbrowse::request(out, ops, line);
        }
        // An AirDrop send is a job like LocalSend's, so it shows in the jobs list with its progress and its Cancel.
        Request::AirDrop {
            peer,
            name,
            paths,
            id,
        } => {
            let job = ops.claim_id();
            let (spec, work) = (
                crate::backend::jobwork::Spec {
                    kind: "send",
                    label: "Sending",
                    target: None,
                },
                crate::backend::jobwork::Work::Send {
                    peer,
                    name,
                    paths,
                    request: id,
                    selection: None,
                    transport: crate::backend::jobwork::SendTransport::AirDrop,
                },
            );
            ops.jobs
                .submit(out, job, spec, work, &ops.detached, &ops.tx);
        }
        Request::Taildrop {
            peer,
            name,
            paths,
            id,
        } => {
            crate::backend::jobwork::taildropsend::request(out, ops, peer, name, paths, id);
        }
        rest => return listing_requests::route((rest, line), out, st, services, gate),
    }
    finish_request(out, ops)
}
