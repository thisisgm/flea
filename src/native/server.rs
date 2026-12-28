//! `flea --backend`: reads requests in order and hands anything slow to a lane, so a copy, a sleeping
//! disk or a dead share never holds up the next request.
use super::jobs::Jobs;
use super::lanes::{Lane, Pending};
use super::platform::{Os, Platform};
use super::search::Session;
use super::sizes::Sizes;
use super::undo::{Journal, Step};
use super::view::{Loaded, Scope, Source, View};
use super::wire::{flag, number, text, Out};
use super::{menu, places, thumbs, trash, wire};
use crate::jsondoc::{self, Json};
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a listing may hold up the requests behind it. Local folders finish well inside it, so a script
/// that lists and then names rows works; past it the listing goes on alone and the window stays live.
const PATIENCE: Duration = Duration::from_millis(400);
/// How long quitting waits for reads. Writes are always finished.
const LAST_READS: Duration = Duration::from_millis(500);
const DEFAULT_FIRST: usize = 120;
/// A listing this long is worth handing back to the OS once it is gone.
const LARGE: usize = 2000;

#[derive(Default)]
pub(super) struct Current {
    pub view: View,
    pub search: Option<Session>,
    /// The rows the last query replaced, for `searchremap`.
    pub before: super::listing::Listing,
    /// Counts listing requests, so one that finishes late can tell it was overtaken.
    asked: u64,
    watch: Option<(PathBuf, <Os as Platform>::Watch)>,
}

#[derive(Default)]
pub(super) struct Writes {
    pub journal: Journal,
    pub trash: trash::Browser,
}

pub(super) struct Shared {
    pub out: Out,
    pub sizes: Sizes,
    pub jobs: Jobs,
    current: Mutex<Current>,
    writes: Mutex<Writes>,
}

impl Shared {
    pub fn current(&self) -> MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn writes(&self) -> MutexGuard<'_, Writes> {
        self.writes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn record(&self, op: &'static str, steps: Vec<Step>) {
        self.writes().journal.record(op, steps);
    }

    /// Reads the open folder again after a write of Flea's own, unless the window has moved on.
    pub fn reload(&self, wire: &str) {
        self.sizes.forget();
        let (asked, scope) = {
            let current = self.current();
            if current.view.source != Source::Folder || current.view.scope.wire != wire {
                return;
            }
            (current.asked, current.view.scope.clone())
        };
        let Ok(loaded) = scope.load() else {
            return;
        };
        let mut current = self.current();
        if current.asked == asked && current.view.scope.wire == wire {
            let old = current.view.show(Source::Folder, loaded);
            current.view.announce(&self.out, DEFAULT_FIRST, None, None);
            drop(current);
            drop(old);
        }
    }

    pub fn changed(&self, wire: &str) {
        self.sizes.forget();
        self.out.line(changed_line(wire));
    }
}

fn changed_line(wire: &str) -> String {
    format!(
        r#"{{"t":"changed","path":"{}"}}"#,
        crate::json::escape(wire)
    )
}

pub struct Server {
    pub(super) shared: Arc<Shared>,
    pub(super) thumbs: thumbs::Pool,
    pub(super) menu: Arc<Mutex<menu::MenuActionState>>,
    pub(super) git: Arc<Mutex<super::git::GitState>>,
    pub(super) next_job: u64,
    reads: Pending,
    writes: Pending,
    listings: Lane,
    pub(super) files: Lane,
    pub(super) transfers: Lane,
    pub(super) archives: Lane,
    pub(super) previews: Lane,
    pub(super) queries: Lane,
    pub(super) peeks: Lane,
    pub(super) measures: Lane,
    notes: Lane,
}

/// What a listing request carries besides where to look.
#[derive(Clone, Copy)]
pub(super) struct Reply {
    pub first: usize,
    pub generation: Option<u64>,
    pub picker: Option<u64>,
}

impl Reply {
    pub fn of(doc: &Json) -> Self {
        Self {
            first: number(doc, "first").map_or(DEFAULT_FIRST, |n| n as usize),
            generation: number(doc, "gen"),
            picker: number(doc, "pickerGen"),
        }
    }
}

impl Server {
    pub fn new(out: Out) -> Self {
        let (reads, writes) = (Pending::default(), Pending::default());
        let home = crate::userfile::home().map_or_else(|_| "/".into(), |home| Os::to_wire(&home));
        let mut current = Current::default();
        current.view.scope = Scope::at(&home);
        Self {
            thumbs: thumbs::Pool::new(out.clone()),
            shared: Arc::new(Shared {
                out,
                sizes: Sizes::default(),
                jobs: Jobs::default(),
                current: Mutex::new(current),
                writes: Mutex::default(),
            }),
            menu: Arc::default(),
            git: Arc::default(),
            next_job: 0,
            listings: Lane::new("flea-list", reads.clone()),
            previews: Lane::new("flea-preview", reads.clone()),
            queries: Lane::new("flea-query", reads.clone()),
            peeks: Lane::new("flea-peek", reads.clone()),
            measures: Lane::new("flea-sizes", reads.clone()),
            files: Lane::new("flea-files", writes.clone()),
            transfers: Lane::new("flea-transfer", writes.clone()),
            archives: Lane::new("flea-archive", writes.clone()),
            notes: Lane::new("flea-notes", writes.clone()),
            reads,
            writes,
        }
    }

    /// Serves until `quit` or the end of input.
    pub fn serve(mut self, input: impl BufRead) {
        for line in input.lines() {
            let Ok(line) = line else { break };
            let Ok(doc) = jsondoc::parse(line.trim()) else {
                continue;
            };
            let command = text(&doc, "c").unwrap_or("");
            if command == "quit" {
                break;
            }
            self.request(command, &doc);
        }
        self.shared.sizes.cancel();
        self.shared.current().search = None;
        self.reads.drain_within(LAST_READS);
        self.writes.drain();
        self.thumbs.close();
        self.shared.current().watch = None;
    }

    pub(super) fn job_id(&mut self) -> u64 {
        self.next_job += 1;
        self.next_job
    }

    /// The row's files, or the paths a request names outright.
    pub(super) fn targets(&self, doc: &Json) -> Vec<PathBuf> {
        let named = super::actions::paths(doc);
        if !named.is_empty() {
            return named;
        }
        self.shared
            .current()
            .view
            .paths(&wire::numbers(doc, "rows"))
    }

    pub(super) fn here(&self) -> String {
        self.shared.current().view.scope.wire.clone()
    }

    /// Runs a change to files off the request loop, in order with every other one, then shows the result.
    /// `change` answers its reply and whether the open folder may have changed.
    pub(super) fn change(
        &mut self,
        change: impl FnOnce(&Shared) -> (String, bool) + Send + 'static,
    ) {
        let (shared, here) = (Arc::clone(&self.shared), self.here());
        self.files.run(move || {
            let (reply, touched) = change(&shared);
            shared.out.line(reply);
            if touched {
                shared.reload(&here);
            }
        });
    }

    /// A change that answers undo steps for the journal.
    pub(super) fn journaled(
        &mut self,
        op: &'static str,
        change: impl FnOnce() -> (String, Vec<Step>) + Send + 'static,
    ) {
        self.change(move |shared| {
            let (reply, steps) = change();
            let touched = !steps.is_empty();
            shared.record(op, steps);
            (reply, touched)
        });
    }

    pub(super) fn list(&mut self, doc: &Json) {
        self.shared.sizes.cancel();
        self.thumbs.reset();
        let wire = text(doc, "path").unwrap_or("/").to_string();
        let mut scope = {
            let mut current = self.shared.current();
            current.search = None;
            current.view.scope.clone()
        };
        scope.go(&wire);
        scope.hidden = flag(doc, "hidden").unwrap_or(scope.hidden);
        order(&mut scope, doc);
        self.show(scope, Reply::of(doc), true);
    }

    /// Reads `scope` on the listing lane and shows it, unless a later request overtakes it.
    pub(super) fn show(&mut self, scope: Scope, reply: Reply, arrive: bool) {
        let shared = Arc::clone(&self.shared);
        let asked = {
            let mut current = shared.current();
            current.asked += 1;
            current.asked
        };
        let (finished, wait) = channel::<Option<String>>();
        self.listings.run(move || {
            // Watched before it is read, so a change during the read is still announced.
            let watch = scope.dir.as_ref().filter(|dir| {
                shared
                    .current()
                    .watch
                    .as_ref()
                    .is_none_or(|(watched, _)| watched != *dir)
            });
            let watch = watch.cloned().and_then(|dir| {
                let (out, wire) = (shared.out.clone(), scope.wire.clone());
                let watch = Os::watch(&dir, move || out.line(changed_line(&wire)))?;
                Some((dir, watch))
            });
            let loaded = match scope.load() {
                Ok(loaded) => loaded,
                Err(error) => {
                    if shared.current().asked == asked {
                        shared.out.error("list", &scope.wire, &error.to_string());
                    }
                    return;
                }
            };
            let small = loaded.rows.len() < LARGE / 4;
            let mut current = shared.current();
            if current.asked != asked {
                return;
            }
            let stale = if watch.is_some()
                || current.watch.as_ref().map(|(dir, _)| dir) != scope.dir.as_ref()
            {
                std::mem::replace(&mut current.watch, watch)
            } else {
                None
            };
            let wire = scope.wire.clone();
            current.view.scope = scope;
            let old = current.view.show(Source::Folder, loaded);
            current
                .view
                .announce(&shared.out, reply.first, reply.generation, reply.picker);
            drop(current);
            let _ = finished.send(arrive.then_some(wire));
            let large = old.len() > LARGE;
            drop((old, stale));
            if large && small {
                crate::heap::give_back();
            }
        });
        match wait.recv_timeout(PATIENCE) {
            Ok(Some(wire)) => self.notes.run(move || places::visited(&wire)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => self.listings.abandon(),
            _ => {}
        }
    }

    /// Shows rows that did not come from reading the open folder.
    pub(super) fn gather(
        &self,
        current: &mut Current,
        rows: super::listing::Listing,
        reply: Reply,
    ) {
        self.thumbs.reset();
        // Overtakes any listing still being read.
        current.asked += 1;
        current.before = current.view.show(
            Source::Gathered,
            Loaded {
                rows,
                open: Vec::new(),
            },
        );
        current.view.announce(
            &self.shared.out,
            reply.first,
            reply.generation,
            reply.picker,
        );
    }
}

pub(super) fn order(scope: &mut Scope, doc: &Json) {
    if let Some(by) = text(doc, "by").or_else(|| text(doc, "order")) {
        scope.order.by = super::listing::SortBy::parse(by);
    }
    scope.order.desc = flag(doc, "desc").unwrap_or(scope.order.desc);
    let dirs_first = flag(doc, "foldersFirst").or_else(|| flag(doc, "dirsFirst"));
    scope.order.dirs_first = dirs_first.unwrap_or(scope.order.dirs_first);
}
