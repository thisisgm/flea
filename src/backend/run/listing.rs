use super::*;

#[path = "retire.rs"]
mod retire;
pub(in crate::backend::run) use retire::trim_after;

// Appends held rest rows in the answer's order and never renumbers; true when rows joined, so a miss can retry.
pub(crate) fn extend_search_listing(st: &mut State, end: usize) -> bool {
    let adopted = st.listing.len();
    if adopted >= end {
        return false;
    }
    let Some(session) = st.search_session.as_mut() else {
        return false;
    };
    // A listing still shown after its freeze draws on the snapshot, which keeps the same rows for a remap.
    let chunk = if st.search_remap.unsent(st.generation) > 0 {
        st.search_remap
            .extend(session, end, adopted)
            .map(|rows| (rows, Vec::new()))
    } else {
        session.take_rest_chunk_with_gio(end, adopted)
    };
    match chunk {
        Some((rows, gio_rows)) if !rows.is_empty() => {
            st.listing.push_search_rows(&rows, &gio_rows);
            true
        }
        _ => false,
    }
}

pub(crate) fn close_search_session(st: &mut State) {
    st.search_remap = Default::default();
    if let Some(session) = st.search_session.take() {
        session.close();
    }
}

// A session walk landed; a held query answers from the whole index, else the standing query is re-run once when it is still the newest.
pub(in crate::backend::run) fn on_search_walked(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
) {
    let before_epoch = crate::backend::searchremap::session_epoch(st);
    let before_gen = st.generation;
    crate::backend::searchremap::freeze(st);
    if let Some(session) = st.search_session.as_mut()
        && session.poll_walked()
    {
        if let Some(answer) = session
            .answer_held()
            .or_else(|| session.re_answer_standing())
        {
            if let Some(delta) = session.pending_delta.take() {
                crate::backend::searchdelta::publish_delta_answer(out, st, tb, pool, &answer, &delta);
            } else {
                emit_session_answer(out, st, tb, pool, &answer);
            }
        } else if let Some((r#gen, n, scanned, ms)) = session.landing_empty() {
            writeln!(
                out,
                "{}",
                crate::backend::searchreq::searched_status_line(
                    n,
                    scanned,
                    ms,
                    r#gen,
                    false,
                    session.partial_reason()
                )
            )
            .ok();
            out.flush().ok();
        }
    }
    if st.generation == before_gen
        && before_epoch.is_some()
        && crate::backend::searchremap::session_epoch(st) == before_epoch
    {
        crate::backend::searchremap::unfreeze_if_current(st);
    }
}

// A new row order invalidates every outstanding index, so the queue goes and no result can be reported against the new listing.
pub fn forget_rows(st: &mut State, pool: &Pool) {
    st.contents.clear();
    st.filter_memo.clear();
    st.generation += 1;
    cancel_all(st, pool);
    st.asked.clear();
    st.thumb_mtimes.clear();
    st.thumb_replies.clear();
    st.window_meta.clear();
    // A list or a sort changes which row an index names, the same reason thumbnails clear their map.
    st.dirsizes.clear();
    st.dircounts.clear();
    st.dirsize_queue.clear();
    st.dircount_queue.clear();
    st.dirsize_worker.cancel();
}

// A worker-built listing lands without a syscall, carrying its own dev and writability.
pub(crate) fn adopt_listed(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    tb: &Tables,
    path: &str,
    done: crate::backend::iomount::ListOut,
    want_changed: bool,
) {
    adopt_listed_as(
        out,
        st,
        pool,
        tb,
        path,
        done,
        Adopt::Listing { want_changed },
    );
}

// A session's empty query lands its folder listing stamped with the gen it claimed.
pub(crate) fn adopt_session(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    tb: &Tables,
    path: &str,
    done: crate::backend::iomount::ListOut,
    r#gen: usize,
) {
    adopt_listed_as(out, st, pool, tb, path, done, Adopt::Session(r#gen));
}

// The first window's stats answer its thumbnail asks, as every later window's do; a lost stat's zeroes are never kept.
fn keep_first_metas(st: &mut State, first_start: usize, metas: &[crate::backend::meta::Meta]) {
    let start = st.window_start(first_start);
    let kept = metas.iter().enumerate().filter(|(_, meta)| meta.mode != 0);
    st.window_meta
        .extend(kept.map(|(i, meta)| (start + i, (meta.mode, meta.mtime, meta.target_is_dir))));
}

// A plain listing may count its changed rows; a session's empty query stamps its gen instead, so the client drops a stale folder answer.
enum Adopt {
    Listing { want_changed: bool },
    Session(usize),
}

fn adopt_listed_as(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    tb: &Tables,
    path: &str,
    done: crate::backend::iomount::ListOut,
    how: Adopt,
) {
    let (want_changed, r#gen) = match how {
        Adopt::Listing { want_changed } => (want_changed, None),
        Adopt::Session(r#gen) => (false, Some(r#gen)),
    };
    // A same-path re-list names added plus removed rows, so a rename counts 2 against a net delta of 0.
    let exact = flea::bytename::text_path(path);
    let same = st.held == Held::List && exact == st.base.as_path();
    let changed = if same && want_changed {
        crate::backend::listing::changed_count(&st.listing, &done.listing)
    } else {
        0
    };
    st.base = exact.into_owned();
    let retired_sizes = st.settled.listed(&st.base, |parent| {
        !st.outline.disabled && st.outline.open.contains(parent)
    });
    let mut replaced = std::mem::replace(&mut st.listing, done.listing);
    replaced.row_recovery.take();
    let retired = retire::Retired::new(retired_sizes, replaced);
    // A list holds a directory now, so only its own re-read counts.
    st.held = Held::List;
    forget_rows(st, pool);
    seed_answered(st, &done.sized);
    keep_first_metas(st, done.first_start, &done.first_metas);
    if r#gen.is_some() {
        crate::backend::answersizes::fill(st, done.first_start, done.first_metas.len());
    }
    let start = st.window_start(done.first_start);
    let rows = start
        ..start
            .saturating_add(done.first_metas.len())
            .min(st.listing.len());
    crate::backend::dirsizereq::seed_watched(st, start, &done.first_metas);
    let base = flea::bytename::path_text(&st.base).into_owned();
    let listed = match r#gen {
        Some(r#gen) => crate::backend::proto::listed_gen_line(
            st.listing.len(),
            done.read_ms,
            done.sort_ms,
            done.dev,
            &base,
            done.writable,
            r#gen,
        ),
        None => crate::backend::proto::say_listed(
            st.listing.len(),
            done.read_ms,
            done.sort_ms,
            done.dev,
            &base,
            done.writable,
        ),
    };
    let listed = crate::backend::rowguard::stamped(listed, st.generation);
    let listed = match st.listing.base_ino {
        Some(ino) => crate::backend::proto::with_folder_identity(&listed, st.listing.base_dev, ino),
        None => listed,
    };
    let listed = if r#gen.is_none() {
        crate::backend::proto::with_class(&listed, crate::backend::rows::folder_class(&st.base))
    } else {
        listed
    };
    let listed = crate::backend::outline::with_open(listed, &st.listing);
    let listed = if same && want_changed {
        crate::backend::proto::with_changed(&listed, changed)
    } else {
        listed
    };
    // Ahead of the pair, so a client that adopts it already knows which opens it drew; a session's folder answer draws none.
    if r#gen.is_none()
        && let Some(drew) = st.outline.drew(&st.base, &st.listing, st.generation)
    {
        writeln!(out, "{}", drew).ok();
    }
    writeln!(out, "{}", listed).ok();
    tb.kinds.borrow_mut().recheck();
    let line = tb.rows_line(
        &st.base,
        &st.listing,
        &done.first_metas,
        start,
        done.first_ms,
    );
    let line = match r#gen {
        Some(r#gen) => crate::backend::rowguard::stamped_gen(line, st.generation, r#gen),
        None => crate::backend::rowguard::stamped(line, st.generation),
    };
    let line = crate::backend::answersizes::with_sizes(line, &st.dirsizes, rows);
    writeln!(out, "{}", line).ok();
    // The client has its rows before one retired watch is removed.
    out.flush().ok();
    if let Some(known) = &done.known {
        st.size_arming.land(known, &mut st.settled);
    }
    retired.tear_down();
}

// Search advances only when the request channel is idle.
pub(in crate::backend::run) fn tick_walkers(
    out: &mut BufWriter<io::Stdout>,
    st: &mut State,
    pool: &Pool,
) {
    // A finished walk hands back its rows in ranked order, which renames every outstanding index.
    if step_search(out, st) {
        forget_rows(st, pool);
    }
}
