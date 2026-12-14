use crate::ipc::agent_wire::{self as rpc, Error, Id};
use std::io::{self, Write};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex, MutexGuard,
};

pub(super) const MAX_BATCH_ITEMS: usize = 64;
const MAX_BATCH_REPLY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(super) struct ReplyBudget(Arc<AtomicUsize>);

impl ReplyBudget {
    pub(super) fn batch(&self, items: usize) -> Batch {
        Batch {
            budget: Arc::clone(&self.0),
            bytes: 0,
            remaining: 0,
            replies: Vec::with_capacity(items),
        }
    }
}

pub(super) struct Batch {
    budget: Arc<AtomicUsize>,
    bytes: usize,
    remaining: usize,
    // Boxed replies retain exactly the bytes charged to the shared budget.
    replies: Vec<Box<str>>,
}

impl Batch {
    pub(super) fn push_reply(&mut self, reply: String) -> bool {
        if !self.reserve(reply.len()) {
            return false;
        }
        self.replies.push(reply.into_boxed_str());
        true
    }

    pub(super) fn push_pending(&mut self) -> usize {
        let index = self.replies.len();
        self.replies.push(Box::default());
        self.remaining += 1;
        index
    }

    fn reserve(&mut self, bytes: usize) -> bool {
        if self
            .budget
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                let total = used + bytes;
                (total <= MAX_BATCH_REPLY_BYTES).then_some(total)
            })
            .is_err()
        {
            return false;
        }
        self.bytes += bytes;
        true
    }

    pub(super) fn write(self, output: &Mutex<impl Write>) -> io::Result<()> {
        if self.replies.is_empty() {
            return Ok(());
        }
        let mut output = lock_output(output)?;
        for (index, reply) in self.replies.iter().enumerate() {
            output.write_all(if index == 0 { b"[" } else { b"," })?;
            output.write_all(&reply.as_bytes()[..reply.len() - 1])?;
        }
        drop(self);
        output.write_all(b"]\n")?;
        output.flush()
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.replies.clear();
        self.budget.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

pub(super) enum Target {
    Single,
    Batch(Arc<Mutex<Option<Batch>>>, usize),
}

impl Target {
    pub(super) fn write(self, reply: String, output: &Mutex<impl Write>) -> io::Result<()> {
        let Self::Batch(batch, index) = self else {
            let mut output = lock_output(output)?;
            output.write_all(reply.as_bytes())?;
            return output.flush();
        };
        let mut pending = batch
            .lock()
            .map_err(|_| io::Error::other("MCP response batch lock poisoned"))?;
        let Some(batch) = pending.as_mut() else {
            return Ok(());
        };
        if !batch.reserve(reply.len()) {
            drop(pending.take());
            drop(pending);
            drop(reply);
            return write_overloaded(output);
        }
        batch.replies[index] = reply.into_boxed_str();
        batch.remaining -= 1;
        if batch.remaining != 0 {
            return Ok(());
        }
        let Some(finished) = pending.take() else {
            return Ok(());
        };
        drop(pending);
        finished.write(output)
    }
}

pub(super) fn write_overloaded(output: &Mutex<impl Write>) -> io::Result<()> {
    let error = Error::new(rpc::OVERLOADED, "MCP batch reply budget exceeded");
    Target::Single.write(rpc::encode_response(Id::Null, Err(error)), output)
}

fn lock_output<W: Write>(output: &Mutex<W>) -> io::Result<MutexGuard<'_, W>> {
    output
        .lock()
        .map_err(|_| io::Error::other("MCP stdout lock poisoned"))
}
