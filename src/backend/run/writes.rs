use super::*;

// Any own write ends a share's held figures: its path can name the open folder by another spelling, such as through a link.
pub(in crate::backend::run) fn note_own_write(st: &mut State) {
    st.own_writes += 1;
    st.listing.forget_unwatched_stats();
}

// A job, archive, combine, convert or delete that ended: it names no path for the search index, and even a failed one may have written.
pub(in crate::backend::run) fn wrote_unnamed(message: &OpMsg) -> bool {
    matches!(
        message,
        OpMsg::JobDone { .. }
            | OpMsg::DetachedDone { .. }
            | OpMsg::Converted { .. }
            | OpMsg::MenuDeleteDone { .. }
    )
}

pub(super) fn inline_write(
    out: &mut impl Write,
    st: &mut State,
    watched: bool,
    tx: &Sender<Event>,
    touched: Vec<PathBuf>,
) {
    contents_written(out, st, watched, tx, &touched);
    if patch_session_paths(st, touched) {
        let _ = tx.send(Event::SearchRefresh);
    }
}

pub(super) fn contents_written(
    out: &mut impl Write,
    st: &mut State,
    watched: bool,
    tx: &Sender<Event>,
    paths: &[PathBuf],
) {
    if !paths.is_empty()
        && let Err(reason) = st.contents.written(paths, &st.base, watched, tx)
    {
        crate::backend::contentsreq::error(out, None, &reason);
    }
}

// An own write's landed paths patch the session index; out-of-scope paths patch nothing.
pub(crate) fn patch_session_paths(st: &mut State, touched: Vec<PathBuf>) -> bool {
    if !touched.is_empty() {
        note_own_write(st);
    }
    let before_epoch = crate::backend::searchremap::session_epoch(st);
    crate::backend::searchremap::freeze(st);
    let patched = st
        .search_session
        .as_mut()
        .is_some_and(|session| session.patch_after_writes(&touched));
    if before_epoch.is_some() && crate::backend::searchremap::session_epoch(st) == before_epoch {
        crate::backend::searchremap::unfreeze_if_current(st);
    }
    patched
}

// An own tag write's files: an open tag pass re-reads exactly their names and the standing query is re-run once they are in.
pub(in crate::backend::run) fn note_tag_writes(st: &mut State, written: &[PathBuf]) {
    if let Some(session) = st.search_session.as_mut() {
        session.note_tags_written(written);
    }
}
