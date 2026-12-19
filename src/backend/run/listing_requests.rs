use super::*;

pub(in crate::backend::run) fn route(
    (request, line): (Request, &str),
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
) -> Control {
    let Services {
        tb,
        pool,
        ops,
        watch,
        fsinfo,
        poller,
        loop_tx,
        ..
    } = services;
    match request {
        Request::Outline {
            rows,
            anchor,
            open,
            enabled,
            first,
        } => {
            if let Some(enabled) = enabled.filter(|_| st.held != Held::List) {
                st.outline.disabled = !enabled;
                return Control::Continue;
            }
            match crate::backend::outline::request(st, &rows, anchor, open, enabled, first) {
                Ok(line) => return requests::read(&line, out, st, services, gate),
                Err(msg) => say(
                    out,
                    &error_line(&FleaError {
                        where_: "outline".into(),
                        path: flea::bytename::path_text(&st.base).into_owned(),
                        msg,
                    }),
                ),
            }
        }
        // A local list lands inline here, a remote one as Event::List; both land through finish.
        Request::List {
            path,
            first,
            hidden,
            want_changed,
            keep,
        } => {
            let tabs = keep.into_iter().map(flea::bytename::exact).collect();
            st.settled.keep(tabs);
            #[cfg(test)]
            crate::backend::renametiming::mark("dispatch_list");
            // The session goes first; start then ends the walk and forgets its rows before the scan.
            close_search_session(st);
            let line = st.outline.list(line);
            let job = listwork::Job {
                path,
                first,
                line,
                hidden,
                want_changed,
                session: None,
            };
            if let listwork::Started::Inline(landed) =
                listwork::start(out, st, pool, watch, gate, job, Arc::clone(&tb.mime))
            {
                land(out, st, tb, pool, watch, fsinfo, poller, *landed);
            }
            // Desktop priors load on their own worker after the first listing, so an empty window starts no thread.
            crate::backend::searchprior::start();
            #[cfg(test)]
            crate::backend::renametiming::mark("list_complete");
        }
        // A set of named paths is not a directory, so the watch stops rather than following its base.
        Request::ListPaths { paths, first } => {
            close_search_session(st);
            watch.stop();
            poller.clear();
            listpaths::answer(out, st, pool, tb, &paths, first, line)
        }
        Request::Filter { query, id } => {
            let line = crate::backend::findnames::requested(&st.listing, &query, id, line);
            say(out, &crate::backend::rowguard::stamped(line, st.generation));
        }
        Request::Window { start, count } => {
            let out = &mut listwork::requestgen::Writer::new(
                out,
                crate::json::field_usize(line, "pickerGen"),
            );
            let start = st.window_start(start);
            if count == 0 {
                say(
                    out,
                    &crate::backend::rowguard::stamped(
                        crate::backend::rows::empty_line(start, 0.0),
                        st.generation,
                    ),
                );
                return Control::Continue;
            }
            match window_metas(st, start, count) {
                Ok((metas, ms)) => {
                    let line = window_line(st, tb, &metas, start, ms);
                    writeln!(
                        out,
                        "{}",
                        crate::backend::rowguard::stamped(line, st.generation)
                    )
                    .ok();
                }
                Err(e) => {
                    writeln!(out, "{}", error_line(&e)).ok();
                }
            }
            out.flush().ok();
        }
        Request::Search {
            path,
            query,
            hidden,
        } => {
            close_search_session(st);
            if finish_search(out, st, true) {
                forget_rows(st, pool);
            }
            st.base = flea::bytename::text_path(&path).into_owned();
            st.listing = Listing::new();
            // A walk holds no directory listing, so neither re-read counts over it.
            st.held = Held::Walk;
            // A walk's matches are not a directory either, so nothing is watched until list asks again.
            watch.stop();
            poller.clear();
            forget_rows(st, pool);
            // The client is told at once that its old rows are gone, then the count grows as matches arrive.
            match search_root_info(&st.base) {
                // A root that answers nothing starts no walk, so no terminal line can strand it.
                Err(e) => {
                    writeln!(out, "{}", error_line(&e)).ok();
                }
                Ok((dev, writable)) => {
                    writeln!(
                        out,
                        "{}",
                        listed_line(
                            0,
                            0.0,
                            0.0,
                            dev,
                            &flea::bytename::path_text(&st.base),
                            writable
                        )
                    )
                    .ok();
                    st.search = Some(Search::new(&path, &query, hidden));
                    st.search_reported = Instant::now();
                }
            }
            out.flush().ok();
        }
        Request::SearchContents { line } => {
            crate::backend::contentsreq::start(&line, out, st, loop_tx)
        }
        Request::SearchCancel => {
            if st.search_session.is_some() {
                // The walk stops, the index stays and the standing query re-answers once; with no walk, silence.
                if let Some(session) = st.search_session.as_mut()
                    && let Some(cancelled) = session.cancel_walk() {
                        match cancelled.answer {
                            Some(answer) => {
                                crate::backend::searchreq::emit_session_answer_cancelled(
                                    out, st, tb, pool, &answer, true,
                                )
                            }
                            None => {
                                writeln!(
                                    out,
                                    "{}",
                                    crate::backend::searchreq::searched_cancelled_line(
                                        0,
                                        cancelled.indexed,
                                        0.0,
                                        cancelled.r#gen
                                    )
                                )
                                .ok();
                            }
                        }
                        out.flush().ok();
                    }
            } else {
                close_search_session(st);
                if finish_search(out, st, true) {
                    forget_rows(st, pool);
                }
            }
        }
        Request::SearchOpen {
            path,
            hidden,
            folder,
        } => {
            // Opening a session cancels today's walk; the listing it was filling stays as it stands.
            if finish_search(out, st, true) {
                forget_rows(st, pool);
            }
            close_search_session(st);
            let folder = if folder.is_empty() {
                path.clone()
            } else {
                folder
            };
            let filter = crate::backend::picker::FileFilter::from_line(line)
                .map(|filter| (filter, Arc::clone(&tb.mime)));
            st.search_session = Some(match filter {
                Some(filter) => Session::open_async_inner(
                    &path,
                    &folder,
                    hidden,
                    loop_tx.clone(),
                    Arc::new(crate::backend::searchwalk::WalkProbes::new()),
                    Some(filter),
                ),
                None => Session::open_async(&path, &folder, hidden, loop_tx.clone()),
            });
            say(out, &searchopened_line(&path));
            out.flush().ok();
        }
        Request::SearchQuery {
            query,
            r#gen,
            count,
            sizes,
        } => {
            let count = count.unwrap_or(FIRST_WINDOW_DEFAULT);
            if let Some(session) = st.search_session.as_mut() {
                session.wish_sizes(sizes);
            }
            if query.is_empty() {
                // The folder answers itself: one readdir in its own sort, the session and its index kept; a remote one scans off the loop.
                let claimed = st
                    .search_session
                    .as_mut()
                    .is_some_and(|session| session.claim_gen(r#gen, &query, count));
                if claimed {
                    let folder = st
                        .search_session
                        .as_ref()
                        .map(|session| session.folder.clone())
                        .unwrap_or_default();
                    let hidden = st
                        .search_session
                        .as_ref()
                        .is_some_and(|session| session.hidden);
                    let walking = st
                        .search_session
                        .as_ref()
                        .is_some_and(|session| session.walking());
                    let session = Some(listwork::ForSession { r#gen, walking });
                    let job = listwork::Job {
                        path: folder.exact_text().to_string(),
                        first: count,
                        line: line.to_string(),
                        hidden,
                        want_changed: false,
                        session,
                    };
                    if let listwork::Started::Inline(landed) =
                        listwork::start(out, st, pool, watch, gate, job, Arc::clone(&tb.mime))
                    {
                        land(out, st, tb, pool, watch, fsinfo, poller, *landed);
                    }
                }
            } else if let Some(session) = st.search_session.as_mut()
                && let Some(answer) = session.ask(r#gen, &query, count, loop_tx) {
                    emit_session_answer(out, st, tb, pool, &answer);
                }
            out.flush().ok();
        }
        Request::SearchClose => {
            if let Some(scope) = st
                .search_session
                .as_ref()
                .map(|session| session.scope.clone())
            {
                close_search_session(st);
                say(out, &searchclosed_line(&scope.exact_text()));
                out.flush().ok();
            }
        }
        Request::Sort {
            by,
            desc: _,
            anchor,
        } => {
            st.outline.sort(line);
            close_search_session(st);
            // The walk owns the listing sort would reorder, so it ends first rather than racing it.
            if finish_search(out, st, true) {
                forget_rows(st, pool);
            }
            let body = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            let base = st.base.clone();
            let listing = st.listing.clone();
            let known = if by == "size"
                && st.held == Held::List
                && !crate::json::field_bool(line, "foldersByName")
                && !crate::backend::iomount::is_remote(&base, &body)
            {
                st.sort_sizes(crate::json::field_bool(line, "settle"))
            } else {
                Default::default()
            };
            let first = crate::json::field_usize(line, "first").filter(|&first| first > 0);
            let mime = std::sync::Arc::clone(&tb.mime);
            let line_owned = line.to_string();
            // A key that names no order is refused by name, so a client's sort mark can only describe the order it got.
            match crate::backend::iomount::call_bulk(&base.clone(), &body, "sort", move || {
                let mut l = listing;
                match crate::backend::ordering::request_known(
                    &mut l,
                    &base,
                    &mime,
                    &line_owned,
                    &known,
                ) {
                    Err(msg) => Err(msg.to_string()),
                    Ok((pass_ms, sort_ms, sized)) => {
                        let dev = crate::backend::fsinfo::dev_of(&base);
                        let writable = crate::backend::ops::dir_writable(&base);
                        Ok((l, pass_ms, sort_ms, sized, dev, writable))
                    }
                }
            }) {
                Err(e) => {
                    writeln!(out, "{}", error_line(&e)).ok();
                }
                Ok(Err(msg)) => {
                    let e = FleaError {
                        where_: "sort".to_string(),
                        path: by.clone(),
                        msg,
                    };
                    writeln!(out, "{}", error_line(&e)).ok();
                }
                Ok(Ok((l, pass_ms, sort_ms, sized, dev, writable))) => {
                    st.listing = l;
                    forget_rows(st, pool);
                    // After forget_rows, which clears the very map this seeds.
                    seed_answered(st, &sized);
                    let line = match anchor.as_deref() {
                        // The listing is a snapshot, so only a path it never held answers -1.
                        Some(anchor) => {
                            let base = listed_line(
                                st.listing.len(),
                                pass_ms,
                                sort_ms,
                                dev,
                                &flea::bytename::path_text(&st.base),
                                writable,
                            );
                            with_anchor(
                                &base,
                                anchor,
                                st.listing
                                    .index_of(&st.base, &flea::bytename::view(anchor))
                                    .map(|index| index as isize)
                                    .unwrap_or(-1),
                            )
                        }
                        None => listed_line(
                            st.listing.len(),
                            pass_ms,
                            sort_ms,
                            dev,
                            &flea::bytename::path_text(&st.base),
                            writable,
                        ),
                    };
                    writeln!(out, "{}", line).ok();
                    if let Some(first) = first {
                        let start = st.listing.first_start(&st.base, anchor.as_deref(), first);
                        write_window(out, st, start, first, tb);
                    }
                }
            }
            out.flush().ok();
        }
        rest => return row_requests::route(rest, line, out, st, services),
    }
    finish_request(out, ops)
}
