use super::{answer, failed_line, worker, Ask, Slot, Turn, MAGICK};
use crate::backend::aliases::Aliases;
use crate::backend::fontinfo::cache;
use crate::backend::mime::Db;
use crate::backend::opsreq::OpMsg;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

struct Job {
    ask: Ask,
    mime: Arc<Db>,
    aliases: Arc<Aliases>,
    tx: Sender<OpMsg>,
    turn: Turn,
}

impl Job {
    fn finish(self, line: String) {
        let _ = self.tx.send(OpMsg::Meta { line });
    }

    fn refuse(self, reason: &str) {
        let line = failed_line(self.ask.id, reason);
        self.finish(line);
    }

    fn run(self) {
        let turn = self.turn;
        let line = answer(
            &self.ask,
            &self.mime,
            &self.aliases,
            &cache::root(),
            MAGICK,
            turn,
            &mut |inner, font, work, input| worker::run(inner, font, work, input, turn),
        );
        self.finish(line);
    }
}

#[derive(Default)]
struct Queue {
    running: bool,
    pending: Option<Job>,
}

struct Lane {
    newest: AtomicU64,
    queue: Mutex<Queue>,
}

impl Lane {
    const fn new() -> Self {
        Self {
            newest: AtomicU64::new(0),
            queue: Mutex::new(Queue {
                running: false,
                pending: None,
            }),
        }
    }

    fn next(&self) -> Option<Job> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let pending = queue.pending.take();
        queue.running = pending.is_some();
        pending
    }
}

// Each surface holds one running job and one newest pending job.
static LANES: [Lane; 2] = [const { Lane::new() }; 2];

fn lane(slot: Slot) -> &'static Lane {
    &LANES[usize::from(slot == Slot::Column)]
}

pub fn spawn(ask: Ask, mime: Arc<Db>, aliases: Arc<Aliases>, tx: Sender<OpMsg>) {
    let options = match ask.check() {
        Ok(options) => options,
        Err(err) => {
            let _ = tx.send(OpMsg::Meta {
                line: failed_line(ask.id, &err),
            });
            return;
        }
    };
    let lane = lane(options.slot);
    let mut queue = lane.queue.lock().unwrap_or_else(|e| e.into_inner());
    let turn = Turn::take(&lane.newest);
    let job = Job {
        ask,
        mime,
        aliases,
        tx,
        turn,
    };
    if let Some(old) = queue.pending.replace(job) {
        old.refuse("cancelled");
    }
    if queue.running {
        return;
    }
    queue.running = true;
    let started = std::thread::Builder::new()
        .name("flea-font-preview".to_owned())
        .spawn(move || {
            while let Some(job) = lane.next() {
                job.run();
            }
        });
    if started.is_err() {
        queue.running = false;
        if let Some(job) = queue.pending.take() {
            job.refuse("the font renderer could not start");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supersession_is_independent_for_quick_look_and_columns() {
        let look = lane(Slot::Look);
        let first = Turn::take(&look.newest);
        let column = Turn::take(&lane(Slot::Column).newest);
        assert!(!first.superseded());
        let next = Turn::take(&look.newest);
        assert!(first.superseded());
        assert!(!next.superseded());
        assert!(!column.superseded());
    }
}
