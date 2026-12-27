use super::*;

pub(super) fn landed(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
) {
    for wd in gate.take_unmounts() {
        unmount(out, st, services, wd);
    }
    let mut visible = false;
    for wd in gate.take_changes() {
        visible |= !st.contents.dirty_initial(Some(wd), false) && services.watch.is_current(wd);
    }
    if visible {
        changed(out, st, services);
    }
}

pub(super) fn follow(
    event: Event,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
) {
    match event {
        Event::Vanished(wd) if services.watch.is_open_folder(wd) => services.watch.ancestry.check(),
        Event::Gone(gone) if !gate.holds() => {
            if crate::backend::unmount::leave_gone(out, st, services.watch, services.poller, gone) {
                clear_contents(st, services.pool);
            }
        }
        Event::Changed(wd) | Event::Vanished(wd) => {
            #[cfg(test)]
            crate::backend::renametiming::mark("watch_begin");
            if !st.contents.dirty_initial(Some(wd), false) {
                if gate.holds() {
                    gate.note_change(wd);
                } else if services.watch.is_current(wd) {
                    changed(out, st, services);
                }
            }
            #[cfg(test)]
            crate::backend::renametiming::mark("watch_end");
        }
        Event::Unmounted(wd) => {
            if gate.holds() {
                gate.note_unmount(wd)
            } else {
                unmount(out, st, services, wd);
            }
        }
        Event::HiddenChanged(wd) if !gate.holds() => {
            if !st.contents.dirty_initial(Some(wd), true)
                && services.watch.hidden
                && services.watch.is_current(wd)
            {
                changed(out, st, services);
            }
        }
        Event::PollChanged(path) if !gate.holds() => {
            if !services.watch.departed
                && crate::backend::outline::watched(&st.listing, &st.base, &path)
            {
                st.listing.forget_unwatched_stats();
                if st.contents.held.is_some() {
                    refresh_contents(out, st, services.loop_tx);
                } else if st.held != Held::List || services.watch.claim_change() {
                    say(out, &changed_line(&st.base));
                }
            }
        }
        Event::PeekChanged(wd) | Event::PeekHiddenChanged(wd) => {
            let visible = matches!(event, Event::PeekChanged(_)) || services.peeks.shows_hidden(wd);
            if visible
                && let Some(path) = services.peeks.path_of(wd)
                && !listing_owns(st, services, path)
            {
                say(out, &changed_line(path));
            }
        }
        Event::PeekOverflow(batch) if !gate.holds() => peek_overflow(out, st, services, &batch),
        Event::WatchOverflow if !gate.holds() => {
            if st.contents.dirty_initial(None, false) || !services.watch.has_open() {
                return;
            }
            if st.contents.held.is_some() {
                refresh_contents(out, st, services.loop_tx);
            } else if services.watch.claim_change() {
                overflow(out, &st.base, services.watch.hidden);
            }
        }
        event => gate.hold(event),
    }
}

// The open folder's watch owns its path even when a column also peeks at it.
fn listing_owns(st: &State, services: &Services<'_>, path: &Path) -> bool {
    path == st.base && (services.watch.has_open() || services.watch.departed)
}

fn changed(out: &mut impl Write, st: &mut State, services: &mut Services<'_>) {
    if st.contents.held.is_some() {
        refresh_contents(out, st, services.loop_tx);
    } else if st.held != Held::List || services.watch.claim_change() {
        services.poller.rebase(&st.base);
        say_changed(out, st);
    }
}

fn peek_overflow(
    out: &mut impl Write,
    st: &State,
    services: &mut Services<'_>,
    batch: &[(i32, crate::backend::watch::Said)],
) {
    use crate::backend::watch::Said;
    for (wd, path, hidden) in services.peeks.paths() {
        if listing_owns(st, services, path) {
            continue;
        }
        let said = batch.iter().find(|(seen, _)| *seen == wd).map(|(_, said)| *said);
        if said.is_some_and(|said| said != Said::Hidden || hidden) {
            say(out, &changed_line(path));
        } else {
            overflow(out, path, hidden);
        }
    }
    for &(wd, said) in batch {
        if said >= Said::Dropped {
            services.peeks.forget(wd);
        }
    }
}

fn overflow(out: &mut impl Write, path: &Path, hidden: bool) {
    // When dot entries are excluded, losing coverage alone does not establish a visible change.
    if hidden {
        say(out, &changed_line(path));
    } else {
        say(
            out,
            &format!(
                r#"{{"t":"watchoverflow","path":"{}"}}"#,
                crate::json::escape(&path.exact_text())
            ),
        );
    }
}

fn unmount(out: &mut impl Write, st: &mut State, services: &mut Services<'_>, wd: i32) {
    let open = services.watch.is_open_folder(wd);
    leave_mount(out, &st.base, services.watch, services.poller, wd);
    if open {
        clear_contents(st, services.pool);
    }
}

fn clear_contents(st: &mut State, pool: &Pool) {
    if st.contents.held.is_some() {
        forget_rows(st, pool);
        st.listing = Listing::new();
    }
}

pub(super) fn contents_written(
    out: &mut impl Write,
    st: &mut State,
    services: &Services<'_>,
    paths: &[PathBuf],
) {
    let Some(held) = &st.contents.held else {
        return;
    };
    // Root writes arrive through the same kernel batch as external writes. Deeper own writes
    // and writes to a root whose watch could not be armed still need to recheck the query.
    if paths.iter().any(|path| {
        path.strip_prefix(&st.base).is_ok_and(|relative| {
            (relative.components().count() > 1 || !services.watch.has_open())
                && (held.ask.hidden
                    || relative
                        .components()
                        .all(|part| !part.as_os_str().as_encoded_bytes().starts_with(b".")))
        })
    }) {
        refresh_contents(out, st, services.loop_tx);
    }
}

fn refresh_contents(out: &mut impl Write, st: &mut State, tx: &Sender<Event>) {
    if let Err(reason) = st.contents.refresh(tx) {
        crate::backend::contentsreq::error(out, None, &reason);
    }
}
