use super::*;

// An own write's landed paths patch the session index; out-of-scope paths patch nothing.
pub(in crate::backend::run) fn patch_session_paths(st: &mut State, touched: Vec<PathBuf>) {
    crate::backend::searchremap::freeze(st);
    if let Some(session) = st.search_session.as_mut() {
        session.patch_after_writes(&touched);
    }
}

// An own tag write's files: an open tag pass re-reads exactly their names and the standing query is re-run once they are in.
pub(in crate::backend::run) fn note_tag_writes(st: &mut State, written: &[PathBuf]) {
    if let Some(session) = st.search_session.as_mut() {
        session.note_tags_written(written);
    }
}
