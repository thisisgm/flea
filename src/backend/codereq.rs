// The code preview: bat colours the asked lines inside the readonly jail, sgr.rs turns its output into role runs, and one request gets one whole reply or none.
use crate::backend::opsreq::OpMsg;
use crate::backend::{jail, sandbox};
use crate::json::{field_bool, field_str, field_usize};
use flea::bytename::ExactText as _;
use std::collections::HashMap;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

#[path = "csvrange.rs"]
mod csvrange;

#[path = "codeargv.rs"]
mod codeargv;
#[path = "codereply.rs"]
mod response;
use response::answer;
#[cfg(test)]
use response::{is_json, judge, load, plain, reply, takes_jq, Verdict};
#[cfg(test)]
use {crate::json::escape, std::process::Stdio};

// Past this many bytes a file is too large to colour.
const LARGE_BYTES: usize = 1_048_576;
// A NUL among the first bytes makes the file binary.
const NUL_WINDOW: usize = 1024;
// A longer line shows the file as plain text, since colouring one costs more than it shows.
const LONG_LINE: usize = 5000;
const MAX_COUNT: usize = 400;
// Only the path where the jail has not exited yet polls at all, so this is that case's step.
const REAP_STEP: Duration = Duration::from_millis(1);

pub struct Ask {
    token: usize,
    slot: String,
    source: Source,
    first: usize,
    count: usize,
    raw: bool,
    csv: Option<u8>,
    record: Option<usize>,
}

enum Source {
    File(String),
    // Bytes the client already holds; name picks the language when lang is empty.
    Text {
        text: String,
        name: String,
        lang: String,
    },
}

impl Ask {
    // Sample input: {"c":"code","token":4,"slot":"look","path":"/home/gm/a.rs","first":40,"count":20}
    // and {"c":"code","token":5,"slot":"fence:2","text":"fn main() {}","name":"x.rs","lang":"","first":1,"count":10}.
    pub fn parse(line: &str) -> Ask {
        let source = match field_str(line, "text") {
            Some(text) => {
                let lang = field_str(line, "lang").unwrap_or_default();
                // A Markdown info string names the language in its first word.
                let lang = lang.split_whitespace().next().unwrap_or("").to_string();
                Source::Text {
                    text,
                    name: field_str(line, "name").unwrap_or_default(),
                    lang,
                }
            }
            None => Source::File(field_str(line, "path").unwrap_or_default()),
        };
        Ask {
            token: field_usize(line, "token").unwrap_or(0),
            slot: field_str(line, "slot").unwrap_or_default(),
            source,
            first: field_usize(line, "first").unwrap_or(1).max(1),
            // Absent is the whole text, which the cap then clamps.
            count: field_usize(line, "count")
                .unwrap_or(MAX_COUNT)
                .clamp(1, MAX_COUNT),
            raw: field_bool(line, "raw"),
            csv: csvrange::delimiter(line),
            record: field_usize(line, "record").map(|n| n.max(1)),
        }
    }

    // None when the window would end past usize::MAX, which a client can ask for and no file reaches.
    fn range(&self) -> Option<String> {
        Some(format!(
            "{}:{}",
            self.first,
            self.first.checked_add(self.count - 1)?
        ))
    }
}

// The jobs of one slot: a newer request on it ends the older job and the older reply is never sent.
enum Run {
    Idle,
    Live(jail::Jailed),
    Cancelled,
}

type Table = Mutex<HashMap<String, (u64, Arc<Mutex<Run>>)>>;
static SLOTS: LazyLock<Table> = LazyLock::new(Default::default);

fn table() -> &'static Table {
    &SLOTS
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Ticket {
    slot: String,
    seq: u64,
    run: Arc<Mutex<Run>>,
}

// Registers the request on its slot at once, in the order requests come in. The older job is marked cancelled here and its jail is ended off the loop, because ending a jail waits for it to go.
pub(super) fn begin(slot: &str) -> Ticket {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let run = Arc::new(Mutex::new(Run::Idle));
    let older = held(table()).insert(slot.to_string(), (seq, Arc::clone(&run)));
    if let Some((_, older)) = older {
        if let Run::Live(mut jailed) = std::mem::replace(&mut *held(&older), Run::Cancelled) {
            std::thread::spawn(move || jail::kill_tree(&mut jailed));
        }
    }
    Ticket {
        slot: slot.to_string(),
        seq,
        run,
    }
}

pub(super) struct Cancellation(Arc<Mutex<Run>>);

impl Cancellation {
    pub(super) fn cancel(self) {
        let previous = std::mem::replace(&mut *held(&self.0), Run::Cancelled);
        if let Run::Live(mut jailed) = previous {
            jail::kill_tree(&mut jailed);
        }
    }
}

impl Ticket {
    pub(super) fn cancellation(&self) -> Cancellation {
        Cancellation(Arc::clone(&self.run))
    }

    // A synchronous preview caller has no wire reply, but must release its completed slot.
    pub(super) fn discard(self) {
        let mut slots = held(table());
        if slots
            .get(&self.slot)
            .is_some_and(|(seq, _)| *seq == self.seq)
        {
            slots.remove(&self.slot);
        }
    }

    pub(super) fn superseded(&self) -> bool {
        matches!(*held(&self.run), Run::Cancelled)
    }

    // Hands the running jail over so a newer request can end it; false when that already happened, and the jail is ended here.
    pub(super) fn attach(&self, mut jailed: jail::Jailed) -> bool {
        let mut run = held(&self.run);
        if matches!(*run, Run::Cancelled) {
            jail::kill_tree(&mut jailed);
            return false;
        }
        *run = Run::Live(jailed);
        true
    }

    // Polls under the lock the older job's end kills under, so a kill never lands on a pid already reaped; None when cancelled.
    fn reap(&self) -> Option<std::io::Result<ExitStatus>> {
        self.reap_until(None)
    }

    pub(super) fn reap_until(
        &self,
        deadline: Option<std::time::Instant>,
    ) -> Option<std::io::Result<ExitStatus>> {
        loop {
            {
                let mut run = held(&self.run);
                match &mut *run {
                    Run::Live(jailed) => match jailed.child.try_wait() {
                        Ok(None)
                            if deadline.is_some_and(|end| std::time::Instant::now() >= end) =>
                        {
                            jail::kill_tree(jailed);
                            *run = Run::Idle;
                            return Some(Err(std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "preview timed out",
                            )));
                        }
                        Ok(None) => {}
                        done => {
                            *run = Run::Idle;
                            return done.transpose();
                        }
                    },
                    _ => return None,
                }
            }
            std::thread::sleep(REAP_STEP);
        }
    }

    // The send and the slot check share one lock with begin, so a reply is either sent before a newer request registers or dropped.
    pub(super) fn finish(self, line: String, tx: &Sender<OpMsg>) {
        let mut slots = held(table());
        if slots
            .get(&self.slot)
            .is_some_and(|(seq, _)| *seq == self.seq)
        {
            slots.remove(&self.slot);
            let _ = tx.send(OpMsg::Meta { line });
        }
    }
}

// Answered on a thread, because a read on a hung mount never returns and the loop waits on nothing.
pub fn spawn(ask: Ask, tx: Sender<OpMsg>) {
    let ticket = begin(&format!("code:{}", ask.slot));
    std::thread::spawn(move || {
        let bat = if sandbox::available() {
            bat_in(&std::env::var_os("PATH").unwrap_or_default())
        } else {
            None
        };
        if let Some(line) = answer(&ask, bat.as_deref(), &ticket) {
            ticket.finish(line, &tx);
        }
    });
}

fn bat_in(path: &std::ffi::OsStr) -> Option<String> {
    sandbox::programs::bat(path).map(|program| program.exact_text().into_owned())
}

#[cfg(test)]
#[path = "codereq_tests.rs"]
mod tests;
