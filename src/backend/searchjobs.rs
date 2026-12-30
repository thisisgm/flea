// One retained execution worker owns the session during an answer; the loop alone publishes it.
use flea::bytename::ExactText as _;
use super::events::Event;
use super::searchreq::{Answer, Cancelled};
use super::searchsession::Session;
use super::state::{State, Tables};
use super::thumbs::Pool;
use crate::error::FleaError;
use std::collections::VecDeque;
use std::io::Write;
use crate::backend::events::Sender;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;

pub(crate) enum Work {
    Query(String, usize, usize, Option<usize>),
    Walked,
    Held,
    Refresh,
    Delta(usize),
    Cancel,
}

// The test query that mutates the locked index and panics inside Session::ask.
#[cfg(test)]
pub(crate) const INJECTED_PANIC_QUERY: &str = "injected-worker-panic";

struct Done {
    session: Session,
    answer: Option<Answer>,
    cancelled: Option<Cancelled>,
    empty: Option<(usize, usize, usize, f64)>,
    meta: Option<super::searchwatch::Delta>,
    failed: Option<FleaError>,
}

struct Worker {
    tx: SyncSender<(Session, Work)>,
    rx: Receiver<Done>,
    handle: JoinHandle<()>,
}

impl Worker {
    fn new(events: Sender<Event>) -> Self {
        let (tx, jobs) = sync_channel::<(Session, Work)>(1);
        let (done, rx) = channel();
        let handle = std::thread::spawn(move || {
            while let Ok((session, work)) = jobs.recv() {
                if done.send(execute(session, work, &events)).is_err() { break; }
                if events.send(Event::SearchReady).is_err() { break; }
            }
        });
        Self { tx, rx, handle }
    }
}

// One piece of work on the session, on the worker or, for an answer bounded by its few narrowed matches, on the loop.
fn execute(mut session: Session, work: Work, events: &Sender<Event>) -> Done {
    let mut cancelled = None;
    let mut empty = None;
    let mut meta = None;
    let ran = catch_unwind(AssertUnwindSafe(|| match work {
        Work::Query(query, r#gen, count, sizes) => {
            session.wish_sizes(sizes);
            session.ask(r#gen, &query, count, events)
        }
        Work::Walked => {
            if session.poll_walked() {
                let answer = session.answer_held().or_else(|| session.re_answer_standing());
                if answer.is_none() { empty = session.landing_empty(); }
                answer
            } else { None }
        }
        Work::Held => {
            if session.hold_until.is_some_and(|until| until <= std::time::Instant::now()) {
                session.answer_held()
            } else { None }
        }
        Work::Refresh | Work::Delta(_) => {
            if matches!(work, Work::Refresh) {
                session.finish_folder_read();
            }
            use super::searchdelta::{DeltaOutcome, StructuralDelta};
            let delta = match work {
                Work::Delta(token) => session.apply_watch_token_outcome(token),
                Work::Refresh if session.answer_debt == super::searchsession::AnswerDebt::Clean => DeltaOutcome::None,
                Work::Refresh if session.watch.is_some() => session.apply_watch_delta_outcome(),
                Work::Refresh => DeltaOutcome::Structural(StructuralDelta::default()),
                _ => unreachable!(),
            };
            match delta {
                DeltaOutcome::Structural(structural) => {
                    let answer = session.answer_watch_delta(structural);
                    if answer.is_none() { empty = session.landing_empty(); }
                    answer
                }
                DeltaOutcome::Meta(delta) => {
                    meta = Some(delta);
                    None
                }
                DeltaOutcome::None => None,
            }
        }
        Work::Cancel => {
            cancelled = session.cancel_walk();
            None
        }
    }));
    // A panic answers nothing, but Done and SearchReady still go out, so the loop's gate frees and says why.
    let (answer, failed) = match ran {
        Ok(answer) => (answer, None),
        Err(_) => {
            let error = super::iomount::internal_failure("search", &session.scope);
            let (scope, folder, hidden) = (
                session.scope.clone(),
                session.folder.clone(),
                session.hidden,
            );
            session
                .probes
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            // A poisoned watch can panic on drop too; none of the failed session's state is reused.
            let _ = catch_unwind(AssertUnwindSafe(|| drop(session)));
            session = Session::open_async(
                &scope.exact_text(),
                &folder.exact_text(),
                hidden,
                events.clone(),
            );
            cancelled = None;
            empty = None;
            meta = None;
            (None, Some(error))
        }
    };
    Done { session, answer, cancelled, empty, meta, failed }
}

struct Previous {
    rest: Option<crate::backend::searchsession::Rest>,
    standing: Option<(usize, String, usize)>,
    walking: bool,
    r#gen: usize,
    epoch: u64,
    announced: bool,
    cancel: Arc<AtomicBool>,
    walk_done: Arc<AtomicBool>,
    cancel_requested: bool,
}

#[derive(Default)]
pub(crate) struct Gate {
    worker: Option<Worker>,
    previous: Option<Previous>,
    waiting: VecDeque<Event>,
    discard: bool,
    r#gen: usize,
}

impl Gate {
    pub(crate) fn busy(&self) -> bool { self.previous.is_some() }

    pub(crate) fn supersede(&mut self, r#gen: usize) {
        if self.busy() && r#gen > self.r#gen { self.discard = true; }
    }

    pub(crate) fn close_after_waiting(&mut self) { self.waiting.push_back(Event::Closed); }

    fn stop(&mut self) {
        if let Some(Worker { tx, rx, handle }) = self.worker.take() {
            drop(tx);
            drop(rx);
            let _ = handle.join();
        }
    }

    // Ordinary events keep their arrival order while a query runs, including windows and scope changes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn route(&mut self, event: Event, st: &mut State, out: &mut impl Write, tb: &Tables,
        pool: &Pool, events: &Sender<Event>, buffered: &mut VecDeque<Event>, listing_busy: bool) -> Option<Event> {
        if matches!(event, Event::SearchReady) {
            self.finish(st, out, tb, pool, buffered);
            return None;
        }
        if let Some(previous) = self.previous.as_mut() {
            if matches!(event, Event::SearchWalked)
                && self.waiting.iter().any(|queued| matches!(queued, Event::SearchWalked))
            {
                return None;
            }
            if let Event::Request(line) = &event {
                let command = crate::json::field_str(line, "c").unwrap_or_default();
                match command.as_str() {
                    "searchcancel" if !previous.walk_done.load(Ordering::Acquire) => {
                        previous.cancel_requested |= !previous.cancel.swap(true, Ordering::Relaxed);
                    }
                    "searchclose" | "quit" => previous.cancel.store(true, Ordering::Relaxed),
                    _ => {}
                }
                let newer = command == "searchquery" && crate::json::field_usize(line, "gen").unwrap_or(0) > self.r#gen;
                // A sort replays after the query in flight, so that query publishes first and is never dropped.
                if newer || matches!(command.as_str(), "searchclose" | "searchopen" | "list" | "listpaths" | "search" | "quit") {
                    self.discard = true;
                }
            }
            self.waiting.push_back(event);
            return None;
        }
        if !listing_busy && st.search_session.is_some()
            && let Event::SearchDelta(token) = event
            && super::searchdelta::try_meta_delta(out, st, tb, pool, token)
        {
            return None;
        }
        let work = if !listing_busy && st.search_session.is_some() {
            match &event {
                Event::Request(line) => match super::proto::parse_request(line) {
                    super::proto::Request::SearchQuery { query, r#gen, count, sizes } if !query.is_empty() => {
                        Some(Work::Query(query, r#gen, count.unwrap_or(super::searchsession::FIRST_WINDOW_DEFAULT), sizes))
                    }
                    super::proto::Request::SearchCancel => Some(Work::Cancel),
                    _ => None,
                },
                Event::SearchWalked => Some(Work::Walked),
                Event::SearchHeld => Some(Work::Held),
                Event::SearchRefresh => Some(Work::Refresh),
                Event::SearchDelta(token) => Some(Work::Delta(*token)),
                _ => None,
            }
        } else { None };
        if let Some(work) = work {
            if !matches!(work, Work::Query(..)) { super::searchremap::freeze(st); }
            let mut session = st.search_session.take().unwrap();
            self.r#gen = match &work { Work::Query(_, r#gen, _, _) => *r#gen, _ => session.last_answered_gen };
            // Row ids move only with a patch or a compaction, and both advance the index epoch.
            let epoch = session.index.lock().unwrap().epoch;
            self.previous = Some(Previous {
                rest: session.pending_rest.take(),
                standing: session.standing.clone(),
                walking: session.standing_while_walking,
                r#gen: session.last_answered_gen,
                epoch,
                announced: session.announced,
                cancel: Arc::clone(&session.probes.cancel),
                walk_done: Arc::clone(&session.walk_done),
                cancel_requested: false,
            });
            self.discard = false;
            // A few narrowed matches answer sooner on the loop than a worker hop and a doorbell wake take.
            if matches!(&work, Work::Query(query, ..) if session.answers_small(query)) {
                let done = execute(session, work, events);
                self.publish(done, st, out, tb, pool, buffered);
                return None;
            }
            let worker = self.worker.get_or_insert_with(|| Worker::new(events.clone()));
            worker.tx.send((session, work)).unwrap_or_else(|_| panic!("search execution worker stopped"));
            None
        } else {
            if let Event::Request(line) = &event
                && matches!(crate::json::field_str(line, "c").as_deref(), Some("searchclose" | "searchopen" | "list" | "listpaths" | "sort" | "search" | "quit")) {
                    self.stop();
                }
            Some(event)
        }
    }

    fn finish(&mut self, st: &mut State, out: &mut impl Write, tb: &Tables, pool: &Pool, buffered: &mut VecDeque<Event>) {
        if !self.busy() { return; }
        let done = self.worker.as_ref().unwrap().rx.recv().expect("search result before its wake");
        self.publish(done, st, out, tb, pool, buffered);
    }

    fn publish(&mut self, mut done: Done, st: &mut State, out: &mut impl Write, tb: &Tables, pool: &Pool, buffered: &mut VecDeque<Event>) {
        let previous = self.previous.take().unwrap();
        // Pending patches, a landing's watch deltas and a delta job all renumber through the same epoch.
        let rest_ids_valid = done.failed.is_none() && done.session.index.lock().unwrap().epoch == previous.epoch;
        if previous.cancel_requested && Arc::ptr_eq(&previous.cancel, &done.session.probes.cancel) {
            done.session.cancel_pending = true;
        }
        if done.failed.is_some() {
            // Only the accepted generation is trustworthy after rebuilding; old row ids and queries are gone.
            done.session.last_answered_gen = previous.r#gen;
        } else if self.discard {
            done.session.pending_rest = if rest_ids_valid { previous.rest } else { None };
            done.session.standing = previous.standing;
            done.session.standing_while_walking = previous.walking;
            done.session.last_answered_gen = previous.r#gen;
            done.session.clear_matches();
            done.session.pending_delta = None;
            done.session.index.lock().unwrap().visible.forget();
            // Only a landing not yet announced owes the standing generation an answer after replay.
            done.session.announced = previous.announced;
        } else if done.answer.is_none() && done.cancelled.is_none() {
            done.session.pending_rest = if rest_ids_valid { previous.rest } else { None };
        }
        st.search_session = Some(done.session);
        if !self.discard {
            if done.answer.is_none() && done.failed.is_none() && done.cancelled.is_none() && rest_ids_valid {
                super::searchremap::unfreeze_if_current(st);
            }
            if let Some(answer) = done.answer {
                super::searchdelta::publish_answer(out, st, tb, pool, &answer);
            } else if let Some(delta) = done.meta {
                super::searchdelta::apply_meta_delta(out, st, tb, pool, delta);
            }
            if let Some(cancelled) = done.cancelled {
                if let Some(answer) = cancelled.answer {
                    super::searchreq::emit_session_answer_cancelled(out, st, tb, pool, &answer, true);
                } else {
                    super::run::say(out, &super::searchreq::searched_cancelled_line(st.listing.len(), cancelled.indexed, 0.0, cancelled.r#gen));
                }
            }
            if let Some(error) = done.failed {
                super::run::say(out, &super::proto::error_line(&error));
            }
            if let Some((r#gen, n, scanned, ms)) = done.empty {
                let reason = st.search_session.as_ref().and_then(Session::partial_reason);
                super::run::say(out, &super::searchreq::searched_status_line(n, scanned, ms, r#gen, false, reason));
            }
        } else if done.failed.is_none() && rest_ids_valid {
            super::searchremap::unfreeze_if_current(st);
        }
        self.waiting.append(buffered);
        // One replay after ordinary events checks both tag and walk completion, regardless of which wake was queued first.
        let mut walked = self.discard && !previous.announced;
        self.waiting.retain(|event| {
            let tick = matches!(event, Event::SearchWalked);
            walked |= tick;
            !tick
        });
        if walked { self.waiting.push_back(Event::SearchWalked); }
        std::mem::swap(buffered, &mut self.waiting);
    }
}

// A refresh that reaches the loop's dispatch enters the execution gate, or queues behind the answer out; with no session there is nothing to re-run.
pub(crate) fn route_refresh(jobs: Option<&mut Gate>, st: &mut State, out: &mut impl Write, tb: &Tables, pool: &Pool, events: &Sender<Event>) {
    if let Some(jobs) = jobs {
        jobs.route(Event::SearchRefresh, st, out, tb, pool, events, &mut VecDeque::new(), false);
    }
}

// A delta that reaches the loop's dispatch enters the execution gate while it owns or can take the session, else the loop reconciles it.
pub(crate) fn route_delta(
    jobs: Option<&mut Gate>,
    token: usize,
    st: &mut State,
    out: &mut impl Write,
    tb: &Tables,
    pool: &Pool,
    events: &Sender<Event>,
) {
    let routed = match jobs {
        // The dispatch arm before this one holds a delta while a listing scan is out, so here the listing is never busy.
        Some(jobs) if jobs.busy() || st.search_session.is_some() => jobs.route(
            Event::SearchDelta(token),
            st,
            out,
            tb,
            pool,
            events,
            &mut VecDeque::new(),
            false,
        ),
        _ => Some(Event::SearchDelta(token)),
    };
    if let Some(Event::SearchDelta(token)) = routed {
        super::searchdelta::on_delta(out, st, tb, pool, token);
    }
}

impl Drop for Gate {
    fn drop(&mut self) { self.stop(); }
}

#[cfg(test)]
#[path = "searchjobs_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchjobs_delta_tests.rs"]
mod delta_tests;

#[cfg(test)]
#[path = "searchjobs_fix_tests.rs"]
mod fix_tests;

#[cfg(test)]
#[path = "searchjobs_inline_tests.rs"]
mod inline_tests;

#[cfg(test)]
#[path = "search510_gate_tests.rs"]
mod walk_gate_tests;
