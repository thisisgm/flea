// The wire side of a search: the loop hands it a slice of walking and it decides what to say, the way thumbreq answers thumb.
use crate::backend::proto::{searched_line, searching_line};
use crate::backend::state::{Held, State};
use crate::backend::timing::since;
use crate::backend::undo::Journal;
use flea::bytename::ExactText as _;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

// A streaming search announces its growing count no more often than this, so a fast walk cannot flood the client's parser.
const SEARCH_REPORT: Duration = Duration::from_millis(100);

// One bounded slice per call, so an opcancel or a keystroke is never behind a whole subtree. Answers
// whether the walk ended in a new row order, which is what the caller forgets its row indices on.
pub fn step_search(out: &mut impl Write, st: &mut State) -> bool {
    let done = match st.search.as_mut() {
        Some(s) => s.step(&mut st.listing),
        None => return false,
    };
    if done {
        return finish_search(out, st, false);
    }
    if st.search_reported.elapsed() >= SEARCH_REPORT {
        st.search_reported = Instant::now();
        let (scanned, ms) = match st.search.as_ref() {
            Some(s) => (s.scanned, since(s.started)),
            None => return false,
        };
        writeln!(out, "{}", searching_line(st.listing.len(), scanned, ms)).ok();
        out.flush().ok();
    }
    false
}

// searched carries the final count after the rows are ranked, so no listed line trails it and every held row index is stale; see docs/protocol.md "searched".
pub fn finish_search(out: &mut impl Write, st: &mut State, cancelled: bool) -> bool {
    let s = match st.search.take() {
        Some(s) => s,
        None => return false,
    };
    let reordered = s.rank(&mut st.listing);
    let ms = since(s.started);
    if !cancelled {
        st.listing.read_ms = Some(ms);
        st.listing.read_rows = s.scanned;
    }
    writeln!(
        out,
        "{}",
        searched_line(st.listing.len(), s.scanned, ms, cancelled)
    )
    .ok();
    out.flush().ok();
    reordered
}

// A session answer's own open line: the walk starts at once and no rows change.
pub fn searchopened_line(path: &str) -> String {
    format!(
        r#"{{"t":"searchopened","path":"{}"}}"#,
        crate::json::escape(path)
    )
}

// A session answer's own close line, after the index is dropped.
pub fn searchclosed_line(path: &str) -> String {
    format!(
        r#"{{"t":"searchclosed","path":"{}"}}"#,
        crate::json::escape(path)
    )
}

// Sample output: {"t":"searched","n":11,"scanned":1040,"ms":12.400,"cancelled":false,"gen":7,"walking":false}
#[cfg(test)]
pub fn searched_gen_line(n: usize, scanned: usize, ms: f64, r#gen: usize, walking: bool) -> String {
    searched_status_line(n, scanned, ms, r#gen, walking, None)
}

pub(crate) fn searched_status_line(
    n: usize,
    scanned: usize,
    ms: f64,
    r#gen: usize,
    walking: bool,
    reason: Option<&str>,
) -> String {
    let reason = reason.unwrap_or(if walking { "walking" } else { "" });
    format!(
        r#"{{"t":"searched","n":{},"scanned":{},"ms":{:.3},"cancelled":false,"gen":{},"walking":{},"partial":{},"partial_reason":"{}"}}"#,
        n,
        scanned,
        ms,
        r#gen,
        walking,
        !reason.is_empty(),
        reason
    )
}

// The relative wire name, directory kind and folder rule flag.
pub(crate) type SearchRow = (String, bool, bool);

// One answered query: the window head's rows in rank order, plus its populations.
pub(crate) struct Answer {
    pub watch_delta: Option<super::searchdelta::StructuralDelta>,
    pub r#gen: usize,
    // Every match, whatever the window holds, less hidden typo rows when typos is false: narrowing scores this set, not the head.
    pub all: Vec<u32>,
    // True when all holds every typo match too; a strict answer leaves out the typo rows it could not show.
    pub typos: bool,
    pub rows: Vec<SearchRow>,
    pub gio_rows: Vec<super::searchindex::GioRow>,
    pub total: usize,
    pub indexed: usize,
    pub walking: bool,
    pub partial: Option<&'static str>,
    pub ms: f64,
    pub count: usize,
    pub scope: PathBuf,
    pub dev: u64,
    pub writable: bool,
}

// A stopped walk's re-answer: the standing query's rows or none, with the generation and frozen index size it keeps.
pub(crate) struct Cancelled {
    pub answer: Option<Answer>,
    pub r#gen: usize,
    pub indexed: usize,
}

// True for a line naming a session query, so the loop collapses a burst before answering.
pub fn is_search_query_line(line: &str) -> bool {
    crate::json::field_str(line, "c").as_deref() == Some("searchquery")
}

// One query line as its parts: the text, the generation and the wanted first window.
pub fn parse_search_query(line: &str) -> (String, usize, Option<usize>) {
    (
        crate::json::field_str(line, "query").unwrap_or_default(),
        crate::json::field_usize(line, "gen").unwrap_or(0),
        crate::json::field_usize(line, "count"),
    )
}

// The collapsed newest query back on the wire, so it answers through the one query arm.
#[cfg(test)]
pub fn render_search_query(query: &(String, usize, Option<usize>)) -> String {
    let count = query
        .2
        .map(|count| format!(r#","count":{}"#, count))
        .unwrap_or_default();
    format!(
        r#"{{"c":"searchquery","query":"{}","gen":{}{}}}"#,
        crate::json::escape(&query.0),
        query.1,
        count
    )
}

// Drains a burst in arrival order, returning its highest generation even when its newest line waits behind a sibling.
pub fn collapse_query_burst(
    rx: &std::sync::mpsc::Receiver<crate::backend::events::Event>,
    line: String,
    buffered: &mut std::collections::VecDeque<crate::backend::events::Event>,
) -> (Option<String>, usize) {
    let mut newest = parse_search_query(&line);
    let mut newest_line = line.clone();
    let mut rest = Vec::new();
    // How many drained siblings arrived before the newest query, so it answers in its own place.
    let mut at = 0;
    while let Ok(event) = rx.try_recv() {
        match event {
            crate::backend::events::Event::Request(next) if is_search_query_line(&next) => {
                let query = parse_search_query(&next);
                if query.1 >= newest.1 {
                    newest = query;
                    newest_line = next;
                    at = rest.len();
                }
            }
            other => rest.push(other),
        }
    }
    let after = rest.split_off(at);
    let now = if at == 0 && newest_line == line {
        Some(line)
    } else {
        buffered.extend(rest);
        buffered.push_back(crate::backend::events::Event::Request(newest_line));
        None
    };
    buffered.extend(after);
    (now, newest.1)
}

// Materialises one answered query as the listing: listed with the count, the first window, then searched with the gen.
pub fn emit_session_answer(
    out: &mut impl Write,
    st: &mut State,
    tb: &crate::backend::state::Tables,
    pool: &crate::backend::thumbs::Pool,
    answer: &Answer,
) {
    emit_session_answer_cancelled(out, st, tb, pool, answer, false);
}

// The cancelled re-answer: the same three lines, with the terminal line naming the stop.
pub fn emit_session_answer_cancelled(
    out: &mut impl Write,
    st: &mut State,
    tb: &crate::backend::state::Tables,
    pool: &crate::backend::thumbs::Pool,
    answer: &Answer,
    cancelled: bool,
) {
    super::searchremap::landing(st, answer.r#gen, &answer.scope);
    let names = answer.rows.iter().map(|(path, _, _)| path.len()).sum();
    let mut listing = super::listing::Listing::with_reserve(names, answer.rows.len());
    listing.search_links = true;
    let gvfs_scope = super::gvfslist::is_gvfs(&answer.scope)
        || st.search_session.as_ref().is_some_and(|session| {
            super::searchread::gvfs::gvfs_class_in(&answer.scope, &session.body).is_some()
        });
    if !answer.gio_rows.is_empty() && gvfs_scope {
        listing.base_dev = answer.dev;
    }
    super::listwork::folder::replace(st, listing);
    st.base = answer.scope.clone();
    st.listing.push_search_rows(&answer.rows, &answer.gio_rows);
    // A session answer is a result list and not a directory, the walk's own Held.
    st.held = Held::Walk;
    super::run::forget_rows(st, pool);
    super::searchremap::record_shown(st, st.generation, answer.total, !cancelled && answer.walking, cancelled, if cancelled { Some("cancelled") } else { answer.partial });
    super::answersizes::fill(st, 0, answer.count);
    writeln!(
        out,
        "{}",
        super::rowguard::stamped(
            super::proto::listed_gen_line(
                answer.total,
                0.0,
                answer.ms,
                answer.dev,
                &answer.scope.exact_text(),
                answer.writable,
                answer.r#gen
            ),
            st.generation
        )
    )
    .ok();
    super::run::write_window_gen(out, st, 0, answer.count, tb, Some(answer.r#gen));
    if cancelled {
        writeln!(
            out,
            "{}",
            searched_cancelled_line(answer.total, answer.indexed, answer.ms, answer.r#gen)
        )
        .ok();
    } else {
        writeln!(
            out,
            "{}",
            searched_status_line(
                answer.total,
                answer.indexed,
                answer.ms,
                answer.r#gen,
                answer.walking,
                answer.partial
            )
        )
        .ok();
    }
    out.flush().ok();
}

// Re-emits the current search window after a metadata-only write without re-scoring or re-ranking.
pub(crate) fn emit_session_refresh(
    out: &mut impl Write,
    st: &mut State,
    tb: &crate::backend::state::Tables,
    pool: &crate::backend::thumbs::Pool,
    r#gen: usize,
    count: usize,
    touched: Option<&std::collections::BTreeSet<PathBuf>>,
) {
    let Some(session) = st.search_session.as_ref() else {
        return;
    };
    let scope = session.scope.clone();
    let (dev, writable) = (session.dev, session.writable);
    let total = st.listing.len().saturating_add(session.pending_rest_count()).saturating_add(st.search_remap.unsent(st.generation));
    let indexed = session.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    let walking = session.walking();
    let partial = session.partial_reason();
    super::searchremap::landing(st, r#gen, &scope);
    super::run::forget_rows(st, pool);
    super::searchremap::record_shown(st, st.generation, total, walking, false, partial);
    super::answersizes::fill(st, 0, count);
    writeln!(
        out,
        "{}",
        super::rowguard::stamped(
            super::proto::listed_gen_line(
                total,
                0.0,
                0.0,
                dev,
                &scope.exact_text(),
                writable,
                r#gen,
            ),
            st.generation,
        )
    )
    .ok();
    super::windowreq::write_window_gen_touched(out, st, 0, count, tb, Some(r#gen), touched);
    writeln!(
        out,
        "{}",
        searched_status_line(total, indexed, 0.0, r#gen, walking, partial)
    )
    .ok();
    out.flush().ok();
}

// The terminal line of a stopped walk: the gen it keeps, walking false, cancelled true.
pub fn searched_cancelled_line(n: usize, scanned: usize, ms: f64, r#gen: usize) -> String {
    format!(
        r#"{{"t":"searched","n":{},"scanned":{},"ms":{:.3},"cancelled":true,"gen":{},"walking":false,"partial":true,"partial_reason":"cancelled"}}"#,
        n, scanned, ms, r#gen
    )
}

// The paths one landed write touched, so the session patches exactly their directories.
pub fn op_write_paths(msg: &crate::backend::opsreq::OpMsg) -> Vec<PathBuf> {
    use crate::backend::opsreq::OpMsg;
    let mut paths = Vec::new();
    match msg {
        OpMsg::CreationReceipt { inner, .. } => return op_write_paths(inner),
        OpMsg::PermissionsApplied { result, .. } => {
            return crate::backend::permissions::work::apply_write_paths(result);
        }
        OpMsg::PermissionsBatchDone { result, .. } => {
            return crate::backend::permissions::work::batch_write_paths(result);
        }
        OpMsg::TransferDone { entry, .. }
        | OpMsg::MergeDone { entry, .. }
        | OpMsg::Trashed { entry, .. }
        | OpMsg::Linked { entry, .. }
        | OpMsg::Pasted {
            entry: Some(entry), ..
        } => paths.extend(Journal::touched_paths(&entry.steps)),
        // The landed steps count whether or not the batch finished.
        OpMsg::BulkRenameDone {
            result: Ok((steps, _)),
            ..
        } => paths.extend(Journal::touched_paths(steps)),
        OpMsg::Duplicated { path, .. } => paths.push(flea::bytename::exact(path)),
        OpMsg::RenameDone { result, .. } | OpMsg::MkdirDone { result, .. } => {
            if let Ok((path, steps)) = result {
                paths.push(path.clone());
                paths.extend(Journal::touched_paths(steps));
            }
        }
        OpMsg::NewFileDone {
            result: Ok((path, _)),
            ..
        } => paths.push(path.clone()),
        OpMsg::RedoDone { touched, .. } | OpMsg::UndoDone { touched, .. } => return touched.dirs.clone(),
        _ => {}
    }
    paths
}

// The files whose tags one landed write changed, so the session re-reads exactly their names and patches no directory.
pub fn op_tag_paths(msg: &crate::backend::opsreq::OpMsg) -> Vec<PathBuf> {
    use crate::backend::opsreq::OpMsg;
    match msg {
        OpMsg::SetTagsDone {
            result: Ok(
                crate::backend::tagsreq::TagOutcome::Done { steps, .. }
                | crate::backend::tagsreq::TagOutcome::Partial { applied: steps, .. },
            ),
            ..
        } => crate::backend::undo::Reached::of(steps).tags,
        OpMsg::RedoDone { touched, .. } | OpMsg::UndoDone { touched, .. } => touched.tags.clone(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[path = "searchreq_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchreq_op_tests.rs"]
mod op_tests;
