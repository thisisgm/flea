// Remote lists use bounded kept readers and answer as events; queued requests replay in Gate, and local lists run inline.
#[cfg(test)]
use crate::backend::events::Event;
use crate::backend::iomount::{ListErr, ListOut};
use crate::backend::proto::{error_line, error_line_with_mode, parse_request, Request};
use crate::backend::run::{adopt_listed, adopt_session, forget_rows};
use crate::backend::searchreq::finish_search;
use crate::backend::state::{Held, State, Tables};
use crate::backend::thumbs::Pool;
use crate::backend::watch::Watch;
use crate::backend::watchpoll::Poller;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
#[path = "listwork_folder.rs"]
pub(super) mod folder;
#[path = "listwork_scanner.rs"]
mod scanner;

// One scan the loop has started and not yet adopted, with the request it answers.
pub struct Job {
    pub path: String,
    pub first: usize,
    // The request line, because ordering and the picker filter read it on the scan's own thread.
    pub line: String,
    pub hidden: bool,
    // The reload count rides the landed listing, so it travels with the job rather than the line.
    pub want_changed: bool,
    // Set when the scan answers a search session's empty query rather than replacing the listing.
    pub session: Option<ForSession>,
    // State::own_writes when the scan started.
    pub own_writes: u64,
}

// The session gen an empty query claimed, and whether its walk was running at the claim.
#[derive(Clone, Copy)]
pub struct ForSession {
    pub r#gen: usize,
    pub walking: bool,
}

// The scan's own answer, carried back on the loop's one channel like a thumbnail's or a size's.
pub struct Done {
    // A failure carries the mode the worker read, because that stat can hang on the same stalled mount.
    pub result: Result<ListOut, ListErr>,
}

// A job and the answer that closes it, so the loop hands the pair over in one argument.
pub struct Landed {
    pub job: Job,
    pub done: Done,
}

#[path = "rowlimit.rs"]
mod rowlimit;
#[path = "listgate.rs"]
mod gate;
pub(crate) use limit::renumbers;
pub use gate::{Gate, Landing};

// What a sort or a window of a remote folder read off the loop.
pub enum Rows {
    Paths(Box<super::listpaths::Recent>),
    Sort(Box<crate::backend::run::sort_request::Remote>),
    Window(crate::backend::windowreq::away::Remote),
    // The root of a plain search, which starts its walk once a server answered for it.
    Search(Box<crate::backend::run::SearchRoot>),
    // A reader thread panicked or could not start, so the gate still clears and answers once.
    Failed {
        error: crate::error::FleaError,
        picker: Option<usize>,
    },
}
pub use rowlimit::RowPermit;
#[path = "listlimit.rs"]
pub(crate) mod limit;
#[path = "requestgen.rs"]
pub(crate) mod requestgen;

// The folder a list names and the manual Reload flag its existing wire already carries.
pub struct Requested {
    path: String,
    reload: bool,
}

pub fn list_path(line: &str) -> Option<Requested> {
    match parse_request(line) {
        Request::List {
            path, want_changed, ..
        } => Some(Requested {
            path,
            reload: want_changed,
        }),
        _ => None,
    }
}

// Replays the requests that waited, in order, until one starts a scan or none is left; true when one asked the loop to quit.
pub fn replay(gate: &mut Gate, mut handle: impl FnMut(&str, &mut Gate) -> bool) -> bool {
    while !gate.holds() {
        let Some(line) = gate.next() else { break };
        if handle(&line, gate) {
            return true;
        }
    }
    false
}

// How start answered: inline runs list_dir on the loop, remote on the kept scan thread.
pub enum Started {
    Inline(Box<Landed>),
    Remote,
}

// Sample input: {"c":"list","path":"/home/gm","outlinePaths":["/home/gm/NAS/share"]}
// An open child mount can block even when its outline root is local.
pub(crate) fn threaded(path: &Path, line: &str, body: &str) -> bool {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return threaded_in(path, line, &table);
    }
    super::iomount::is_remote(path, body)
        || crate::json::field_str_array(line, "outlinePaths")
            .iter()
            .map(Path::new)
            .any(|child| child.starts_with(path) && super::iomount::is_remote(child, body))
}

fn threaded_in(path: &Path, line: &str, table: &super::mountinfo::MountTable) -> bool {
    super::iomount::is_remote_in(path, table)
        || crate::json::field_str_array(line, "outlinePaths")
            .iter()
            .map(Path::new)
            .any(|child| child.starts_with(path) && super::iomount::is_remote_in(child, table))
}

// Classifies once, so the local path costs no more than v0.3.8's inline call.
pub fn start(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    watch: &mut Watch,
    gate: &mut Gate,
    job: Job,
    mime: Arc<super::mime::Db>,
) -> Started {
    // A new listing replaces whatever the walk was filling, so the walk ends before the scan starts.
    if finish_search(out, st, true) {
        forget_rows(st, pool);
    }
    // Cached snapshot checks POLLPRI on every read, so any mount change is seen immediately.
    let snap = super::iomount::mount_snapshot().ok();
    let is_threaded = match &snap {
        Some(snap) => threaded_in(&flea::bytename::view(&job.path), &job.line, &snap.table),
        None => threaded(&flea::bytename::view(&job.path), &job.line, ""),
    };
    if !is_threaded {
        if let Some(listed) = folder::restore(st, &job) {
            return Started::Inline(Box::new(Landed {
                job,
                done: Done { result: Ok(listed) },
            }));
        }
        let stamp = folder::Stamp::arm(&job);
        let watch_lease = watch.lease();
        let tx = gate.answers();
        let mut known = if crate::json::field_str(&job.line, "by").as_deref() == Some("size")
            && !crate::json::field_bool(&job.line, "foldersByName")
            && crate::json::field_str(&job.line, "folderSize").as_deref() != Some("items")
        {
            let open = super::outline::open_paths(&job.line);
            st.settled.snapshot(
                &flea::bytename::view(&job.path),
                Default::default(),
                |parent| open.contains(parent),
            )
        } else {
            Default::default()
        };
        // Only a folder read again earns watches, so passing through one costs none.
        let again = st.held == Held::List && st.base == *flea::bytename::view(&job.path);
        if again && crate::json::field_str(&job.line, "by").as_deref() == Some("size") {
            known.pass = Some(st.size_arming.begin(&st.dirsize_worker.watch));
        }
        let known = Arc::new(known);
        let shared = Arc::clone(&known);
        let attach = move |mut result: Result<ListOut, ListErr>| {
            if let Ok(listed) = &mut result {
                folder::Stamp::attach(stamp, listed);
                listed.known = Some(known);
            }
            result
        };
        let result = if let Some(snap) = snap.as_ref().filter(|s| super::meta::reach::has_server(&s.table)) {
            match super::iomount::prepare_local(&job, mime, watch_lease, tx, shared, Arc::clone(&snap.table)) {
                Ok((true, finish)) => {
                    let path = job.path.clone();
                    let mount = super::iomount::mount_key_in(&flea::bytename::view(&path), &snap.table);
                    gate.begin(job);
                    gate.scan(path, mount, move |_| attach(finish()));
                    return Started::Remote;
                }
                Ok((false, finish)) => finish(),
                Err(error) => Err(error),
            }
        } else {
            let body = snap.as_ref().map_or("", |snap| &*snap.body);
            super::iomount::list_dir_known(
                job.path.clone(), job.hidden, job.first, job.line.clone(), mime, watch_lease, tx, body, shared,
            )
        };
        let result = attach(result);
        return Started::Inline(Box::new(Landed {
            job,
            done: Done { result },
        }));
    }
    // Lease the pump into Ask so detached outline workers keep the descriptor open if Watch drops.
    let watch_lease = watch.lease();
    let (path, line, hidden, first) = (job.path.clone(), job.line.clone(), job.hidden, job.first);
    let mount = match &snap {
        Some(snap) => super::iomount::mount_key_in(&flea::bytename::exact(&path), &snap.table),
        None => super::iomount::mount_key(&flea::bytename::exact(&path), ""),
    };
    gate.begin(job);
    gate.scan(path.clone(), mount.clone(), move |tx| {
        let result = super::iomount::scan_dir(path, hidden, first, line, mime, watch_lease, tx);
        super::iomount::clear_stuck(&mount);
        result
    });
    Started::Remote
}

pub use finishing::{finish, finish_session};
#[path = "listwork_finish.rs"]
mod finishing;

#[cfg(test)]
#[path = "listwork_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "listwork_scanner_tests.rs"]
mod scanner_tests;

#[cfg(test)]
#[path = "listwork_event_tests.rs"]
mod event_tests;
