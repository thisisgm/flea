use super::*;

// One landing for the inline list and the answered scan: finish, then figures and the poll for a listing that landed.
#[allow(clippy::too_many_arguments)]
pub(in crate::backend::run) fn land<W: Write>(
    out: &mut W,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    watch: &mut Watch,
    fsinfo: &mut FsInfo,
    poller: &crate::backend::watchpoll::Poller,
    landed: listwork::Landed,
) {
    if let Some(scan) = landed.job.session {
        listwork::finish_session(out, st, tb, pool, watch, landed, scan);
        return;
    }
    // Fresh figures and the poll belong to a listing that landed, never one that failed.
    let path = landed.job.path.clone();
    if listwork::finish(out, st, tb, pool, watch, poller, landed) {
        // After the rows, because a statfs beside gio's own listing slows it on the share.
        fsinfo.list_arrived(&flea::bytename::view(&path), &st.listing);
        // Every open outline folder uses the same remote poll path as its root.
        poller.set(flea::bytename::exact(path));
        poller.set_children(
            st.listing
                .outline_open
                .iter()
                .map(|name| st.base.join(flea::bytename::view(name))),
        );
    }
}

// The listed folder's change line, after an open search session patches that folder's own entries.
pub(in crate::backend::run) fn say_changed(out: &mut impl Write, st: &mut State) {
    crate::backend::searchremap::freeze(st);
    if let Some(session) = st.search_session.as_mut() {
        session.row_cache.clear();
        let folder = session.folder.clone();
        session.patch_open_dir(&folder);
    }
    say(out, &changed_line(&st.base));
}

// One answer, written and flushed: the four read-only requests below differ only in what they say.
pub(crate) fn say(out: &mut impl Write, line: &str) {
    writeln!(out, "{}", line).ok();
    out.flush().ok();
}

// Listing-gate replays enter the same execution gate as requests read by the main loop.
