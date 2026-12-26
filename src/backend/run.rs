#[cfg(test)]
#[path = "contents_roundtrip_tests.rs"]
mod contents_roundtrip_tests;
#[cfg(test)]
#[path = "contents_tests.rs"]
mod contents_tests;
#[cfg(test)]
#[path = "trashthumb_protocol_tests.rs"]
mod trashthumb_protocol_tests;
use super::windowreq;
#[cfg(test)]
use super::windowreq::window_metas;
pub use super::windowreq::{write_window, write_window_gen};
use crate::backend::archivereq::{formats_line, start_archive, start_convert};
use crate::backend::convert;
use crate::backend::dirsizereq::{
    queue_dirsizes, report_done as report_dirsize, seed_answered, start_next,
};
use crate::backend::events::{spawn_op_forwarder, Event, Sender};
use crate::backend::fsinfo::fsinfo_line;
use crate::backend::fsinforeq::FsInfo;
use crate::backend::listing::Listing;
use crate::backend::listpaths;
use crate::backend::listwork::{self, Gate};
use crate::backend::opsdispatch::{
    cancel_transfer, do_mkdir, do_newfile, do_permissions_batch, report_op, resolve_rows,
    start_duplicate, start_menu_transfer, start_redo, start_trash, start_undo, Ops,
};
use crate::backend::opsreq::OpMsg;
use crate::backend::peekwatch::PeekWatch;
use crate::backend::proto::with_anchor;
use crate::backend::proto::{
    error_line, listed_line, parse_request, paths_line, thumbed_line, Request,
};
use crate::backend::search::Search;
use crate::backend::searchjobs::route_delta;
use crate::backend::searchreq::{
    collapse_query_burst, emit_session_answer, finish_search, is_search_query_line, op_tag_paths,
    op_write_paths, searchclosed_line, searchopened_line, step_search,
};
use crate::backend::searchsession::{Session, FIRST_WINDOW_DEFAULT};
use crate::backend::state::{Held, State, Tables};
use crate::backend::thumbcache::Cache;
use crate::backend::thumbreq::{cancel_all, cancel_row, report_done, thumb_rows};
#[cfg(test)]
use crate::backend::thumbs::Done;
use crate::backend::thumbs::Pool;
use crate::backend::thumbwrite::sweep_own_temps;
use crate::backend::unmount::leave_mount;
use crate::backend::watch::{changed_line, Watch};
use crate::backend::{flashop, flashslot};
use crate::error::FleaError;
use crate::heap;
use flea::bytename::ExactText as _;
use std::collections::VecDeque;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Wider pools settle sooner and answer input later, so the pool follows the cores within these bounds; see AGENTS.md "Thumbnail requests".
const MIN_THUMB_WORKERS: usize = 4;
const MAX_THUMB_WORKERS: usize = 10;

// Asked only when the pool starts, because counting the cores reads this process's cgroup files.
fn thumb_workers() -> usize {
    let cores = std::thread::available_parallelism().map_or(MIN_THUMB_WORKERS, |cores| cores.get());
    cores.clamp(MIN_THUMB_WORKERS, MAX_THUMB_WORKERS)
}

// The whole shutdown budget: a running job is killed at the pool's own 20 s deadline, so waiting longer than that can never cut one short.
pub(crate) const DRAIN_LIMIT: Duration = Duration::from_secs(25);
// The UI gives up on a silent child after this; the budget above stays under it (ui/Backend.qml quitDeadline).
pub(crate) const UI_QUIT_DEADLINE_SECS: u64 = 30;
const _: () = assert!(DRAIN_LIMIT.as_secs() < UI_QUIT_DEADLINE_SECS);
const _: () = assert!(crate::backend::archivework::CANCEL_DRAIN_SECS < DRAIN_LIMIT.as_secs());

// The loop stops on Quit; every other request continues it, because errors are responses.
#[derive(PartialEq)]
enum Control {
    Continue,
    Quit,
}

// The same on x86_64 and aarch64.
pub(crate) const SIGXFSZ: i32 = 25;

// Caught, a write past `ulimit -f` answers EFBIG instead of ending the backend, and every program it starts gets the default back.
pub(crate) fn catch_file_size_signal() {
    extern "C" fn on_file_size(_: i32) {}
    unsafe extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    unsafe { signal(SIGXFSZ, on_file_size as extern "C" fn(i32) as usize) };
}

// Grow the descriptor table past 64 while single-threaded so multi-threaded batch deletes avoid RCU stalls.
fn grow_fd_table() {
    unsafe extern "C" {
        fn close(fd: i32) -> i32;
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }
    // SAFETY: F_DUPFD_CLOEXEC duplicates fd 0 to a fresh cloexec fd >= 256; close releases that owned fd.
    let fd = unsafe { fcntl(0, flea::forkjail::F_DUPFD_CLOEXEC, 256) };
    if fd >= 0 { unsafe { close(fd) }; }
}

// Errors are responses, so the loop never exits on a bad request.
pub fn run() -> i32 {
    catch_file_size_signal();
    if let Some(status) = super::model3dreq::worker_entry() {
        return status;
    }
    // Before the first listing, because a threshold glibc has already ratcheted strands the next arena on the heap.
    const BACKEND_MAX_ARENAS: i32 = 2;
    heap::cap_arenas(BACKEND_MAX_ARENAS);
    heap::pin_mmap_threshold();
    grow_fd_table();
    // After the worker entries return, so only a window's backend sweeps; the sweep runs on its own thread, so the first listing never waits.
    super::archivework::workhome::sweep_at_start();
    let mut out = BufWriter::new(io::stdout());
    let tb = Tables::load();
    heap::give_back();
    let (tx, rx, inbox) = match super::inbox::open() {
        Ok(open) => open,
        Err(e) => {
            say(&mut out, &error_line(&e));
            return 1;
        }
    };
    super::meta::reach::tell(tx.clone());
    let mut st = State::new(super::dirsizeworker::Worker::new(tx.clone()));
    let (op_tx, op_rx) = channel::<OpMsg>();
    let mut ops = Ops::new_shared(op_tx.clone());
    let op_events = tx.clone();
    ops.tx = super::lazy::DeferredSender::new(move || {
        spawn_op_forwarder(op_rx, op_events);
        op_tx
    });
    let pool = Pool::lazy(
        thumb_workers,
        &tb,
        super::thumbcache::default_root(),
        tx.clone(),
    );
    let cache = Cache::new();
    // One flash at a time beside transfers; its worker reports on its own channel, joined the same way.
    let (flash_tx, flash_rx) = channel::<flashslot::FlashMsg>();
    let mut flash = flashslot::Ctx::new(flash_tx.clone());
    let flash_events = tx.clone();
    flash.tx = super::lazy::DeferredSender::new(move || {
        flashslot::spawn_forwarder(flash_rx, flash_events);
        flash_tx
    });
    let mut inbox = inbox.start(super::inbox::STDIN, tx.clone(), Arc::clone(&ops.live));
    let mut fsinfo = FsInfo::new(tx.clone());
    let loop_tx = tx.clone();
    // The descriptor starts on first use, still armed before the listing scan.
    let mut watch = Watch::start(tx.clone());
    let mut peeks = PeekWatch::start(tx.clone());
    let poller = super::watchpoll::Poller::new(tx.clone());
    // Issue 144: requests that land while a list scan is out wait here and replay in order; see src/backend/listwork.rs.
    let mut gate = Gate::new(loop_tx.clone());
    // Drained events wait here in order, so a collapsed query burst loses no sibling line.
    let mut buffered: VecDeque<Event> = VecDeque::new();
    let mut search_jobs = super::searchjobs::Gate::default();
    let mut services = Services {
        tb: &tb,
        pool: &pool,
        cache: &cache,
        ops: &mut ops,
        flash: &mut flash,
        watch: &mut watch,
        peeks: &mut peeks,
        fsinfo: &mut fsinfo,
        poller: &poller,
        loop_tx: &loop_tx,
    };
    loop {
        start_next(&mut st);
        // A request or any send wakes the loop here, with no hop through another thread; only search still needs idle ticks, and its walk rests while a waiting request names rows.
        let event = match buffered.pop_front() { Some(ev) => {
            ev
        // A walk adds rows, so it takes no step while a sort or a window out reads them.
        } _ => if st.search.is_none() || gate.reading() || services.ops.undo.rows_waiting() {
            match inbox.next(&rx) {
                Some(e) => e,
                None => break,
            }
        } else {
            inbox.hand_over();
            match rx.try_recv() {
                Ok(e) => e,
                // Search takes one bounded step before checking requests again.
                Err(TryRecvError::Empty) => {
                    tick_walkers(&mut out, &mut st, &pool);
                    continue;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }};
        let Some(event) = collapse_burst(
            &rx,
            event,
            &mut buffered,
            st.search_session.is_some() || search_jobs.busy(),
            gate.holds(),
            &mut search_jobs,
        ) else {
            continue;
        };
        let Some(event) = requests::route_main_event(
            event,
            &mut st,
            &mut out,
            &mut services,
            &mut gate,
            &mut search_jobs,
            &mut buffered,
        ) else {
            continue;
        };
        if dispatch_event(
            event,
            &mut out,
            &mut st,
            &mut services,
            &mut gate,
            Some(&mut search_jobs),
        ) == Control::Quit
        {
            break;
        }
    }
    close_search_session(&mut st);
    st.nearby.close();
    st.contents.clear();
    st.dirsize_worker.cancel();
    drain_buffered(
        &mut out,
        &mut st,
        &mut ops,
        &mut flash,
        (&rx, buffered),
        &pool,
        &cache,
    );
    0
}

// A burst answers only its newest query, in its own place; a held burst collapses too, as the session a deferred searchopen opens is not visible yet.
fn collapse_burst(
    rx: &Receiver<Event>,
    event: Event,
    buffered: &mut VecDeque<Event>,
    session: bool,
    held: bool,
    jobs: &mut super::searchjobs::Gate,
) -> Option<Event> {
    match event {
        Event::Request(line) if is_search_query_line(&line) && (session || held) => {
            let (now, r#gen) = collapse_query_burst(rx, line, buffered);
            jobs.supersede(r#gen);
            now.map(Event::Request)
        }
        other => Some(other),
    }
}

mod dispatch;
mod drain;
mod landing;
mod listing;
mod listing_requests;
pub(super) mod mailbox;
mod preview_requests;
mod requests;
mod row_requests;
mod thumbwarm;
mod writes;

use dispatch::dispatch_event;
#[cfg(test)]
use dispatch::{dispatch, dispatch_inner};
#[cfg(test)]
pub(crate) use drain::drain;
use drain::drain_buffered;
pub use drain::let_go_of_client;
#[cfg(test)]
pub(crate) use drain::search_root_info;
pub(crate) use drain::SearchRoot;
pub(crate) use landing::say;
use landing::land;
#[cfg(test)]
pub(crate) use landing::say_changed;
#[cfg(not(test))]
use landing::say_changed;
pub(in crate::backend) use listing_requests::sort_request;

pub use listing::forget_rows;
pub(crate) use listing::{
    adopt_listed, adopt_session, close_search_session, extend_search_listing,
};
use listing::{on_search_walked, tick_walkers};
#[cfg(test)]
use requests::handle_line;
#[cfg(test)]
pub(crate) use writes::patch_session_paths;
#[cfg(not(test))]
use writes::patch_session_paths;
use writes::{note_own_write, note_tag_writes, wrote_unnamed};

#[path = "run_rows.rs"]
mod row_needs;
use row_needs::rows_needed;

// The loop's own state a request reads and changes, passed whole from the dispatch to the handler.
struct Services<'a> {
    tb: &'a Tables,
    pool: &'a Pool,
    cache: &'a Cache,
    ops: &'a mut Ops,
    flash: &'a mut flashslot::Ctx,
    watch: &'a mut Watch,
    peeks: &'a mut PeekWatch,
    fsinfo: &'a mut FsInfo,
    poller: &'a super::watchpoll::Poller,
    loop_tx: &'a Sender<Event>,
}

#[cfg(test)]
struct RequestContext<'a> {
    tb: &'a Tables,
    pool: &'a Pool,
    cache: &'a Cache,
    ops: &'a mut Ops,
    flash: &'a mut flashslot::Ctx,
    watch: &'a mut Watch,
    peeks: &'a mut PeekWatch,
    fsinfo: &'a mut FsInfo,
    poller: &'a super::watchpoll::Poller,
    loop_tx: &'a Sender<Event>,
    gate: &'a mut Gate,
}

#[cfg(test)]
#[path = "run_tags_tests.rs"]
mod tags_tests;

#[cfg(test)]
#[path = "run_empty_tests.rs"]
mod empty_tests;

#[cfg(test)]
#[path = "run/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "run_gate_tests.rs"]
mod gate_tests;

#[cfg(test)]
#[path = "run_jobs_tests.rs"]
mod jobs_tests;

#[cfg(test)]
#[path = "run_session_tests.rs"]
mod session_wire_tests;

#[cfg(test)]
#[path = "run_hold_tests.rs"]
mod hold_wire_tests;

#[cfg(test)]
#[path = "run_search_landing_tests.rs"]
mod search_landing_tests;

#[cfg(test)]
#[path = "viewerorder_tests.rs"]
mod viewerorder_tests;

#[cfg(test)]
#[path = "run_git_tests.rs"]
mod git_wire_tests;

#[cfg(test)]
#[path = "run_emptytrash_tests.rs"]
mod emptytrash_tests;

#[cfg(test)]
#[path = "run_searchorder_tests.rs"]
mod searchorder_tests;

#[cfg(test)]
#[path = "run_menu_targets_tests.rs"]
mod menu_targets_tests;

fn finish_request(out: &mut impl Write, ops: &mut Ops) -> Control {
    super::renamework::flush_pending(ops);
    ops.jobs.refresh_undo(out, &ops.journal);
    Control::Continue
}

#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod flashprobe_tests;
