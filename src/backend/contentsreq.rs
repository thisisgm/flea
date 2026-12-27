use super::contents::{self, Ask, Done, Outcome};
use super::events::Event;
use super::state::{Held, State, Tables};
use super::thumbs::Pool;
use crate::backend::events::Sender;
use crate::error::FleaError;
use crate::json::{escape, field_str};
use flea::ui_logic_file_search::ContentsMatches;
use std::io::Write;
#[path = "contentsaway.rs"]
pub(crate) mod away;
#[path = "contentsguard.rs"]
mod guard;
#[path = "contentsorder.rs"]
pub(super) mod order;

pub use away::Landing;
#[path = "contentspublish.rs"]
mod publish;
use publish::{publish_done, cancel_line};

const METADATA_CHUNK_BYTES: usize = 128 * 1024;
// One text byte may become six bytes in a JSON Unicode escape.
const JSON_TEXT_ESCAPE_BYTES: usize = 6;
// The path appears as hexadecimal bytes plus display text with JSON escaping.
const RAW_PATH_ENVELOPE_BYTES: usize = 8;
const MATCH_ENVELOPE_BYTES: usize = 256;

// Contents publications keep their own worker, generation and raw identity while invalidating row indices.
pub fn forget_rows(st: &mut State, pool: &Pool) {
    let contents = std::mem::take(&mut st.contents);
    super::run::forget_rows(st, pool);
    st.contents = contents;
}

pub fn start(line: &str, out: &mut impl Write, st: &mut State, tx: &Sender<Event>, watch: &super::watch::Watch) {
    match Ask::parse(line) {
        Err(reason) => error(out, None, &reason),
        Ok(ask) => {
            if !st.contents.accepts(ask.r#gen) {
                return;
            }
            if let Err(reason) = st.contents.submit(ask.clone(), tx, watch.lease()) {
                error(out, Some(&ask), &reason);
            }
        }
    }
}

pub fn intercept(
    line: &str,
    request: &super::proto::Request,
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    tx: &Sender<Event>,
) -> bool {
    if let Some(refused) = refusal(line, st) {
        super::run::say(out, &refused);
        return true;
    }
    match request {
        super::proto::Request::List { .. }
        | super::proto::Request::ListPaths { .. }
        | super::proto::Request::Search { .. }
        | super::proto::Request::SearchOpen { .. } => {
            st.contents.clear();
            false
        }
        super::proto::Request::Window { start, count } if st.contents.held.is_some() => {
            window(out, st, tb, *start, *count, tx);
            true
        }
        super::proto::Request::Sort { anchor, .. } if st.contents.held.is_some() => {
            order::sort(line, anchor.as_deref(), out, st, tb, pool, tx);
            true
        }
        super::proto::Request::SearchCancel if st.contents.busy() || st.contents.held.is_some() => {
            cancel(out, st, false);
            true
        }
        super::proto::Request::SearchClose
            if st.contents.busy() || st.contents.has_scope() || st.contents.held.is_some() =>
        {
            cancel(out, st, true);
            true
        }
        _ => false,
    }
}

pub fn error(out: &mut impl Write, ask: Option<&Ask>, reason: &str) {
    let error = FleaError {
        where_: "searchcontents".into(),
        path: ask.map_or("", |ask| &ask.path).into(),
        msg: contents::message("search.contents.failed", reason),
    };
    let mut line = super::proto::error_line(&error);
    if let Some(ask) = ask {
        line.insert_str(line.len() - 1, &format!(r#", "gen":{}"#, ask.r#gen));
    }
    super::run::say(out, &line);
}

pub fn done(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    tx: &Sender<Event>,
    mut done: Done,
    watches: (&mut super::watch::Watch, &super::watchpoll::Poller),
) {
    let armed = done.armed.take();
    let departure = st.contents.incoming_departure();
    let (ask, outcome, close, refresh) = match st.contents.finish(done, tx) {
        Ok(Some(finished)) => finished,
        result => {
            if let Some((wd, _)) = armed {
                watches.0.abandon_wd(wd);
            }
            if let Err(reason) = result.and_then(|_| st.contents.start(tx)) {
                error(out, None, &reason);
            }
            return;
        }
    };
    if !refresh && matches!(outcome, Outcome::Failed(_))
        && let Some(departure) = departure
    {
        use publish::LeftRoot;
        let path = flea::bytename::view(&ask.path);
        let left = match departure {
            contents::Departure::Vanished => LeftRoot::Gone(
                path.parent().unwrap_or(std::path::Path::new("/")).to_path_buf(),
            ),
            contents::Departure::Unmounted(wd) => LeftRoot::Unmounted(wd),
        };
        if let Some((wd, mount)) = armed {
            watches.0.set_incoming(wd, mount);
        }
        publish::incoming_departed(out, st, pool, watches, &ask, left);
        return;
    }
    if let Some((wd, mount)) = armed {
        if matches!(outcome, Outcome::Ready(_)) {
            watches.0.set_incoming(wd, mount);
        } else {
            watches.0.abandon_wd(wd);
        }
    }
    match outcome {
        Outcome::Ready(snapshot) => publish::ready(out, st, tb, pool, tx, watches, (snapshot, refresh)),
        Outcome::Failed(reason) if !refresh => error(out, Some(&ask), &reason),
        Outcome::Cancelled if !refresh || close => cancel_line(out, &ask, close),
        _ => {}
    }
}

pub fn land(
    landing: Landing,
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    tx: &Sender<Event>,
    watches: (&mut super::watch::Watch, &super::watchpoll::Poller),
) -> bool {
    match st.contents.away.landed(landing) {
        None => return false,
        Some(away::Work::Window { start, count, read }) => land_window(out, st, tb, start, count, read),
        Some(away::Work::Sort(remote)) => order::land(out, st, tb, pool, *remote),
        Some(away::Work::Done(done)) => publish_done(out, st, tb, pool, tx, watches, *done),
        Some(away::Work::Discard) => {}
    }
    true
}

pub fn cancel(out: &mut impl Write, st: &mut State, close: bool) {
    if close {
        super::run::close_search_session(st);
        let _ = super::searchreq::finish_search(out, st, true);
    }
    if let Some((ask, close)) = st.contents.cancel(close) {
        cancel_line(out, &ask, close);
    }
}

pub(super) fn metadata(out: &mut impl Write, st: &State, start: usize, count: usize) {
    let Some(held) = &st.contents.held else {
        return;
    };
    let end = start.saturating_add(count).min(held.matches.len());
    let mut from = start.min(end);
    if from == end {
        super::run::say(
            out,
            &ContentsMatches {
                r#gen: held.ask.r#gen as u64,
                listing: st.generation,
                start: from,
                matches: Vec::new(),
            }
            .window_line(start.min(end)),
        );
    }
    while from < end {
        let mut to = from;
        let mut bytes = 0;
        while to < end && (to == from || bytes < METADATA_CHUNK_BYTES) {
            bytes += held.matches[to].line.len() * JSON_TEXT_ESCAPE_BYTES
                + held.matches[to].path_bytes.len() * RAW_PATH_ENVELOPE_BYTES
                + MATCH_ENVELOPE_BYTES;
            to += 1;
        }
        super::run::say(
            out,
            &ContentsMatches {
                r#gen: held.ask.r#gen as u64,
                listing: st.generation,
                start: from,
                matches: held.matches[from..to].to_vec(),
            }
            .window_line(start.min(end)),
        );
        from = to;
    }
}

fn emit_rows(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    window: (usize, usize),
    metas: Vec<super::meta::Meta>,
    ms: f64,
    cache_meta: bool,
) {
    let Some(held) = &st.contents.held else {
        return;
    };
    let r#gen = held.ask.r#gen;
    let start = window.0;
    st.window_meta.clear();
    if cache_meta {
        for (offset, meta) in metas.iter().enumerate() {
            st.window_meta
                .insert(start + offset, (meta.mode, meta.mtime, meta.target_is_dir));
        }
    }
    let line = tb.rows_line(&st.base, &st.listing, &metas, start, ms);
    st.contents.window = window;
    st.contents.window_rows = metas;
    super::run::say(out, &super::rowguard::stamped_gen(line, st.generation, r#gen));
}

pub(super) fn emit_window_rows(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    window: (usize, usize),
    read: Result<(Vec<super::meta::Meta>, f64), FleaError>,
) {
    match read {
        Ok((metas, ms)) => emit_rows(out, st, tb, window, metas, ms, true),
        // A failed first-window stat still answers zeroed rows to end the listing hold, then reports the mount error.
        Err(error) => {
            let metas = super::meta::lost_window(&st.listing, window.0, window.1);
            emit_rows(out, st, tb, window, metas, 0.0, false);
            super::run::say(out, &super::proto::error_line(&error));
        }
    }
}

pub(super) fn rows_local(out: &mut impl Write, st: &mut State, tb: &Tables, start: usize, count: usize) {
    let Some(held) = &st.contents.held else { return };
    let (metas, ms) = away::stat_local_window(&st.base, &st.listing, &held.matches, start, count);
    emit_rows(out, st, tb, (start, count), metas, ms, true);
}

pub(crate) fn land_window(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    start: usize,
    count: usize,
    read: Result<(Vec<super::meta::Meta>, f64), FleaError>,
) {
    match read {
        Ok((metas, ms)) => {
            metadata(out, st, start, count);
            emit_rows(out, st, tb, (start, count), metas, ms, true);
        }
        Err(error) => super::run::say(out, &super::proto::error_line(&error)),
    }
}

pub fn window(out: &mut impl Write, st: &mut State, tb: &Tables, start: usize, count: usize, tx: &Sender<Event>) {
    if count > contents::MAX_WINDOW {
        return error(out, None, "invalid contents window");
    }
    let Some(held) = &st.contents.held else { return };
    let start = start.min(st.listing.len());
    let snap = match super::iomount::mount_snapshot() {
        Ok(snap) => snap,
        Err(err) => {
            let line = super::proto::error_line(&away::mountinfo_failure("window", &st.base, err));
            return super::run::say(out, &line);
        }
    };
    if !snap.table.is_remote(&st.base) {
        metadata(out, st, start, count);
        return super::meta::reach::with_mounts(&snap.table, || {
            rows_local(out, st, tb, start, count);
        });
    }
    let Some(stat) = away::prepare_remote_window(
        st.base.clone(), std::sync::Arc::clone(&snap.table), &st.listing, &held.matches, (start, count),
        #[cfg(test)] away::Stage::Window,
    ) else {
        metadata(out, st, start, count);
        return emit_rows(out, st, tb, (start, count), Vec::new(), 0.0, true);
    };
    st.contents.away.read(tx, move || away::Work::Window { start, count, read: stat() });
}

// Every contents read or operation refuses a request that is not one well-formed document; each hit names its own exact file.
pub fn refusal(line: &str, st: &State) -> Option<String> {
    st.contents.held.as_ref()?;
    let command = field_str(line, "c").unwrap_or_default();
    guard::document(line)
        .is_err()
        .then(|| identity_error(&command))
}

fn identity_error(command: &str) -> String {
    super::proto::error_line(&FleaError {
        where_: "contentsidentity".into(),
        path: command.into(),
        msg: contents::message("search.contents.identity", ""),
    })
}
