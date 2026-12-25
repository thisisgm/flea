use super::*;

pub(super) fn handle_with_jobs(
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    search_jobs: Option<&mut crate::backend::searchjobs::Gate>,
) -> Control {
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
                gate.holds(),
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
    if crate::backend::contentsreq::intercept(line, &request, out, st, services.tb, services.pool) {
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
        Request::Permissions { line } => say(out, &ops.permissions.handle(&line, &mut ops.journal)),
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
            let paths = resolve_rows(
                crate::json::field_str_array(&line, "paths"),
                &rows,
                &st.base,
                &st.listing,
            );
            let cursor = crate::json::field_str(&line, "cursorPath").or_else(|| {
                crate::json::field_usize(&line, "cursor").map(|index| {
                    resolve_rows(Vec::new(), &[index], &st.base, &st.listing)
                        .into_iter()
                        .next()
                        .unwrap_or_default()
                })
            });
            crate::backend::opsdispatch::request_menu_action(out, ops, line, paths, cursor);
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
