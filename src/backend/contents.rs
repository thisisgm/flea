//! One serialized contents worker, with query generations independent of listing numbering.
#[path = "contentsparse.rs"]
pub(super) mod parse;
#[path = "contentsworker.rs"]
mod worker;
use super::events::{Event, Sender};
use crate::jsondoc::{self, Json};
use flea::ui_logic_file_search::ContentsMatch;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    Arc,
};
use std::thread::JoinHandle;

pub(super) const MAX_WINDOW: usize = 4096;

#[derive(Clone)]
pub struct Ask {
    pub path: String,
    pub query: String,
    pub hidden: bool,
    pub r#gen: usize,
    pub count: usize,
    pub(super) picker_filter: Option<Arc<super::picker::FileFilter>>,
}

impl Ask {
    fn empty_folder_contents(&self) -> Option<Snapshot> {
        self.picker_filter
            .as_ref()
            .filter(|filter| filter.directories_only())?;
        Some(Snapshot {
            ask: self.clone(),
            matches: Vec::new(),
            rule_hidden: HashSet::new(),
            scanned: 0,
            dev: 0,
            writable: false,
            ms: 0.,
            partial: false,
        })
    }

    // Sample input: {"c":"searchcontents","path":"/tmp/example","query":"needle","gen":1,"count":10}
    pub fn parse(line: &str) -> Result<Self, String> {
        let doc = jsondoc::parse(line)?;
        let text = |key| {
            doc.get(key)
                .and_then(Json::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("invalid {key}"))
        };
        let integer = |key| match doc.get(key) {
            Some(Json::Num(n)) => n.parse::<usize>().map_err(|_| format!("invalid {key}")),
            _ => Err(format!("invalid {key}")),
        };
        let path = text("path")?;
        let query = text("query")?;
        let r#gen = integer("gen")?;
        let count = match doc.get("count") {
            None => super::searchsession::FIRST_WINDOW_DEFAULT,
            Some(_) => integer("count")?,
        };
        let hidden = match doc.get("hidden") {
            None => false,
            Some(Json::Bool(value)) => *value,
            _ => return Err("invalid hidden".into()),
        };
        if !flea::bytename::view(&path).is_absolute()
            || flea::bytename::is_refused(&path)
            || query.is_empty()
            || query.contains(['\0', '\n', '\r'])
            || r#gen == 0
            || count > MAX_WINDOW
        {
            return Err("invalid contents request".into());
        }
        Ok(Self {
            path,
            query,
            hidden,
            r#gen,
            count,
            picker_filter: super::picker::FileFilter::from_line(line).map(Arc::new),
        })
    }
}

pub struct Snapshot {
    pub ask: Ask,
    pub matches: Vec<ContentsMatch>,
    pub(super) rule_hidden: HashSet<usize>,
    pub scanned: usize,
    pub dev: u64,
    pub writable: bool,
    pub ms: f64,
    /// Some path under the root could not be read, so the matches cover only what could.
    pub partial: bool,
}

pub enum Outcome {
    Ready(Snapshot),
    Failed(String),
    Cancelled,
}
pub struct Done {
    pub ticket: u64,
    pub result: Outcome,
    pub armed: Option<(i32, PathBuf)>,
}

#[cfg(test)]
impl Done {
    pub(crate) fn unarmed(ticket: u64, result: Outcome) -> Self {
        Self { ticket, result, armed: None }
    }
}

struct Live {
    ticket: u64,
    ask: Ask,
    stop: Arc<AtomicBool>,
    join: JoinHandle<()>,
    refresh: bool,
}

#[derive(Default)]
pub struct Slot {
    ticket: u64,
    newest: usize,
    live: Option<Live>,
    pending: Option<Ask>,
    watch: Option<super::watch::WatchLease>,
    refresh_due: bool,
    // The worker records its descriptor before scanning, while the old view still owns its watch.
    initial_watch: Option<Arc<AtomicI32>>,
    cancelled: Option<Ask>,
    scope: Option<Ask>,
    closing: bool,
    muted: bool,
    pub held: Option<Snapshot>,
    pub(super) order: Option<String>,
    pub(super) window: (usize, usize),
    pub(super) window_rows: Vec<super::meta::Meta>,
    pub(crate) away: super::contentsreq::away::Gate,
    #[cfg(test)]
    pub probe: Arc<worker::Probe>,
    #[cfg(test)]
    pub program: Option<PathBuf>,
}

impl Slot {
    pub fn accepts(&self, r#gen: usize) -> bool {
        r#gen > self.newest
    }
    pub fn busy(&self) -> bool {
        self.live.is_some() || self.pending.is_some()
    }
    pub fn has_scope(&self) -> bool {
        self.scope.is_some()
    }

    // The folder tree the newest search reads.
    pub fn scope_path(&self) -> Option<&str> {
        self.scope.as_ref().map(|ask| ask.path.as_str())
    }

    pub fn submit(&mut self, ask: Ask, tx: &Sender<Event>, watch: super::watch::WatchLease) -> Result<(), String> {
        if ask.r#gen <= self.newest {
            return Ok(());
        }
        self.newest = ask.r#gen;
        self.closing = false;
        self.muted = false;
        self.cancelled = None;
        self.scope = Some(ask.clone());
        self.pending = Some(ask);
        self.watch = Some(watch);
        self.refresh_due = false;
        self.initial_watch = None;
        if let Some(live) = &self.live {
            live.stop.store(true, Ordering::Release);
        }
        self.start(tx)
    }

    pub fn refresh(&mut self, tx: &Sender<Event>) -> Result<(), String> {
        if self.initial_watch.is_none() && !self.closing && !self.muted
            && self.held.as_ref().is_some_and(|held| held.ask.r#gen == self.newest)
        {
            self.refresh_due = true;
            self.start(tx)?;
        }
        Ok(())
    }

    pub(super) fn dirty_initial(&mut self, wd: Option<i32>, hidden: bool) -> bool {
        let Some(watch) = &self.initial_watch else { return false };
        let armed = watch.load(Ordering::Acquire);
        let observes = armed >= 0 && wd.is_none_or(|wd| wd == armed);
        if observes && (!hidden || self.scope.as_ref().is_some_and(|ask| ask.hidden)) {
            self.refresh_due = true;
        }
        observes
    }

    pub(super) fn initial_landed(&mut self, tx: &Sender<Event>) -> Result<(), String> {
        self.initial_watch = None;
        self.start(tx)
    }

    pub(super) fn start(&mut self, tx: &Sender<Event>) -> Result<(), String> {
        if self.live.is_some() {
            return Ok(());
        }
        let refresh = self.pending.is_none();
        let ask = if refresh && std::mem::take(&mut self.refresh_due) {
            self.held.as_ref().filter(|held| held.ask.r#gen == self.newest)
                .map(|held| held.ask.clone())
        } else {
            self.pending.take()
        };
        let Some(ask) = ask else { return Ok(()) };
        let watch = self.watch.take();
        self.initial_watch = watch.as_ref().map(|_| Arc::new(AtomicI32::new(-1)));
        let initial_watch = self.initial_watch.clone();
        self.ticket += 1;
        let ticket = self.ticket;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let work = ask.clone();
        let tx = tx.clone();
        let mounts = super::iomount::mount_table()
            .unwrap_or_else(|_| super::mountinfo::MountTable::empty());
        #[cfg(test)]
        let probe = self.probe.clone();
        #[cfg(test)]
        let program = self.program.clone();
        let join = std::thread::Builder::new()
            .name("flea-contents".into())
            .spawn(move || {
                let armed = watch.and_then(|watch| arm(&work, &mounts, watch, &tx));
                if let (Some(initial), Some((wd, _))) = (initial_watch, &armed) {
                    initial.store(*wd, Ordering::Release);
                }
                let result = worker::run(
                    &work,
                    &worker_stop,
                    mounts,
                    #[cfg(test)]
                    program,
                    #[cfg(test)]
                    &probe,
                );
                let _ = tx.send(Event::Contents(Done { ticket, result, armed }));
            })
            .map_err(|error| {
                self.initial_watch = None;
                error.to_string()
            })?;
        self.live = Some(Live {
            ticket,
            ask,
            stop,
            join,
            refresh,
        });
        Ok(())
    }

    pub fn cancel(&mut self, close: bool) -> Option<(Ask, bool)> {
        if self.closing {
            return None;
        }
        self.watch = None;
        self.refresh_due = false;
        self.initial_watch = None;
        let pending = self.pending.take();
        if self.cancelled.is_none() {
            self.cancelled = pending.or_else(|| self.live.as_ref().map(|live| live.ask.clone()));
        }
        self.closing = close;
        if close {
            self.cancelled = self.scope.take().or_else(|| self.cancelled.take());
        }
        if let Some(live) = &self.live {
            live.stop.store(true, Ordering::Release);
            None
        } else {
            if close {
                self.newest = 0;
            }
            if close {
                self.cancelled.take().map(|ask| (ask, true))
            } else {
                None
            }
        }
    }

    pub fn finish(
        &mut self,
        done: Done,
        tx: &Sender<Event>,
    ) -> Result<Option<(Ask, Outcome, bool, bool)>, String> {
        if !self
            .live
            .as_ref()
            .is_some_and(|live| live.ticket == done.ticket)
        {
            return Ok(None);
        }
        let live = self.live.take().expect("matched contents ticket");
        let _ = live.join.join();
        if self.pending.is_some() {
            return Ok(None);
        }
        let cancelled = live.stop.load(Ordering::Acquire);
        let close = self.closing;
        if close {
            self.newest = 0;
        }
        if self.muted {
            return Ok(None);
        }
        if live.refresh {
            self.start(tx)?;
        } else if cancelled || !matches!(done.result, Outcome::Ready(_)) {
            self.refresh_due = false;
            self.initial_watch = None;
        }
        Ok(Some((
            self.cancelled.take().unwrap_or(live.ask),
            if cancelled {
                Outcome::Cancelled
            } else {
                done.result
            },
            close,
            live.refresh,
        )))
    }

    pub fn clear(&mut self) {
        if let Some(live) = &self.live {
            live.stop.store(true, Ordering::Release);
        }
        self.pending = None;
        self.watch = None;
        self.refresh_due = false;
        self.initial_watch = None;
        self.cancelled = None;
        self.scope = None;
        self.away.clear_read();
        self.held = None;
        self.order = None;
        self.window = (0, 0);
        self.window_rows.clear();
        self.newest = 0;
        self.muted = true;
    }
}

fn arm(
    ask: &Ask,
    mounts: &super::mountinfo::MountTable,
    lease: super::watch::WatchLease,
    tx: &Sender<Event>,
) -> Option<(i32, PathBuf)> {
    use super::{iomount, watch::Watch};
    let path = flea::bytename::exact(&ask.path);
    let mount = iomount::mount_key_plain_in(&path, mounts);
    let root = path.clone();
    let late = tx.clone();
    let wd = iomount::call_with_flag_in(
        &path, mounts, "searchcontents", iomount::CALL_DEADLINE, iomount::STUCK_TTL,
        move |wd| { let _ = late.send(Event::AbandonWatch(wd)); },
        move || Watch::add_raw(lease.raw_fd(), &root),
    ).ok()?;
    Some((wd, mount))
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.clear();
        if let Some(live) = self.live.take() {
            let _ = live.join.join();
        }
    }
}

#[cfg(test)]
pub(crate) use worker::rules::{root_dev as worker_root_dev, root_writable as worker_root_writable};

pub fn message(key: &str, reason: &str) -> String {
    crate::i18n::I18n::load_for_current_session(crate::i18n::Paths::default()).tr_args(key, &[reason])
}
