use super::{answer, failed_line, worker, Ask, Slot, Specimen, Turn, MAGICK};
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

// Each backend has one column and one Quick Look. A code face can render beside
// either static specimen without revoking its reply. Each lane holds one running
// and one newest pending request, even when the font is on an unresponsive mount.
static LANES: [Lane; 4] = [const { Lane::new() }; 4];

fn lane(slot: Slot, specimen: &Specimen) -> &'static Lane {
    let surface = usize::from(slot == Slot::Column) * 2;
    &LANES[surface + usize::from(matches!(specimen, Specimen::Code(_)))]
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
    let lane = lane(options.slot, &options.specimen);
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
    fn supersession_is_independent_for_slots_and_static_vs_code() {
        let inks = std::array::from_fn(|_| String::from("#112233"));
        let sheet = Specimen::Sheet(Some(inks.clone()));
        let code = Specimen::Code(inks);
        let look_sheet = lane(Slot::Look, &sheet);
        let column_sheet = lane(Slot::Column, &sheet);
        let look_code = lane(Slot::Look, &code);
        let column_code = lane(Slot::Column, &code);
        let first = Turn::take(&look_sheet.newest);
        let column = Turn::take(&column_sheet.newest);
        let code = Turn::take(&look_code.newest);
        let column_code = Turn::take(&column_code.newest);
        assert!(!first.superseded());
        let next = Turn::take(&lane(Slot::Look, &Specimen::Legacy).newest);
        assert!(first.superseded());
        assert!(!next.superseded());
        assert!(!column.superseded());
        assert!(!code.superseded());
        assert!(!column_code.superseded());
    }
}
