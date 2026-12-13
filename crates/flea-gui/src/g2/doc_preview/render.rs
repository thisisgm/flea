//! A surface's own render thread: it opens each document once, reads every page size once, and renders the pages still wanted.
use super::poppler::{ExtractedText, Failure};
use gpui::RenderImage;
use std::{
    cell::Cell,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

/// A document as one open of it, so a reply for a document since closed is told from the one open now.
pub type DocId = u64;

/// The pages of one document still wanted, which the thread reads before each render.
type Wanted = Mutex<(DocId, Vec<(usize, u32)>)>;

/// A document whose sizes are read on idle steps: the list so far, the next page to read and the reads its open answered.
struct Pending {
    doc: DocId,
    sizes: Vec<(f64, f64)>,
    from: usize,
    opened: usize,
}

/// Pages a single page reads at its open; the rest are read once the thread is idle.
const FIRST_SIZES: usize = 2;
/// Sizes read per idle step, so a queued render waits for at most one step.
const SIZE_STEP: usize = 256;

pub enum Job {
    Open {
        doc: DocId,
        path: PathBuf,
        continuous: bool,
    },
    Render {
        doc: DocId,
        page: usize,
        width: u32,
    },
    Text {
        doc: DocId,
        page: usize,
    },
    Close {
        doc: DocId,
    },
}

pub enum Reply {
    /// Quick Look's sizes in points, `read` of them read and the rest standing in as the first page's until `Sizes`; a column open answers no sizes and `read` 0.
    Opened {
        doc: DocId,
        sizes: Vec<(f64, f64)>,
        read: usize,
    },
    /// The full size list of a document opened before every size was read, built over idle steps, `read` more of them read.
    Sizes {
        doc: DocId,
        sizes: Vec<(f64, f64)>,
        read: usize,
    },
    OpenFailed {
        doc: DocId,
        failure: Failure,
    },
    Rendered {
        doc: DocId,
        page: usize,
        width: u32,
        image: Arc<RenderImage>,
        took: Duration,
    },
    Text {
        doc: DocId,
        page: usize,
        text: ExtractedText,
    },
    RenderFailed {
        doc: DocId,
        page: usize,
        width: u32,
    },
}

/// The wanted list's document while the renderer drops: no queued open or render runs.
const CLOSING: DocId = DocId::MAX;

#[cfg(test)]
thread_local! {
    // Set while a test builds surfaces it answers by hand, so no reply reaches its scheduler from another thread.
    static INERT: Cell<bool> = const { Cell::new(false) };
    // The same for Markdown's parse, layout and picture workers, for a test that sets their documents itself.
    pub(crate) static MARKDOWN_INERT: Cell<bool> = const { Cell::new(false) };
}

/// Runs `make` with renderers that start no thread, for tests that feed their surfaces every reply themselves.
#[cfg(test)]
pub fn without_threads<R>(make: impl FnOnce() -> R) -> R {
    INERT.set(true);
    let made = make();
    INERT.set(false);
    made
}

/// Runs `make` with Markdown workers that start no thread, for tests that set each document's state by hand.
#[cfg(test)]
pub fn without_markdown_threads<R>(make: impl FnOnce() -> R) -> R {
    MARKDOWN_INERT.set(true);
    let made = make();
    MARKDOWN_INERT.set(false);
    made
}

/// The renderer threads whose surfaces dropped; `reap` joins them once the event loop has returned.
static REAPER: Mutex<Vec<thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// The handle a surface keeps; dropping it skips the queued work and hands its thread to the reaper, never waiting on the UI thread.
pub struct Renderer {
    jobs: Option<mpsc::Sender<Job>>,
    pub replies: async_channel::Receiver<Reply>,
    next: Cell<DocId>,
    wanted: Arc<Wanted>,
    thread: Option<thread::JoinHandle<()>>,
    // An inert renderer keeps its reply channel open without a thread.
    #[cfg(test)]
    _outbox: Option<async_channel::Sender<Reply>>,
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if let Ok(mut wanted) = self.wanted.lock() {
            *wanted = (CLOSING, Vec::new());
        }
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            if let Ok(mut reaper) = REAPER.lock() {
                // Each finished handle joins at once, so the list holds only threads still ending their step.
                let old = std::mem::take(&mut *reaper);
                reaper.reserve(old.len() + 1);
                for handle in old {
                    if handle.is_finished() {
                        let _ = handle.join();
                    } else {
                        reaper.push(handle);
                    }
                }
                reaper.push(thread);
            }
        }
    }
}

/// The dropped renderers still waiting for their join; the drop joins every handle already finished, so this holds only threads still ending their step.
pub fn reaper_len() -> usize {
    REAPER.lock().map(|reaper| reaper.len()).unwrap_or(0)
}

/// Joins every renderer thread dropped so far; main calls it once the event loop has returned.
pub fn reap() {
    let threads = REAPER
        .lock()
        .map(|mut reaper| std::mem::take(&mut *reaper))
        .unwrap_or_default();
    for thread in threads {
        let _ = thread.join();
    }
}

impl Renderer {
    pub fn spawn() -> Self {
        let (jobs, inbox) = mpsc::channel();
        let (outbox, replies) = async_channel::unbounded();
        let wanted = Arc::new(Mutex::new((0, Vec::new())));
        #[cfg(test)]
        if INERT.get() {
            return Renderer {
                jobs: None,
                replies,
                next: Cell::new(0),
                wanted,
                thread: None,
                _outbox: Some(outbox),
            };
        }
        let shared = Arc::clone(&wanted);
        let thread = thread::Builder::new()
            .name("flea-pdf".into())
            .spawn(move || work(inbox, outbox, &shared))
            .ok();
        Renderer {
            jobs: Some(jobs),
            replies,
            next: Cell::new(0),
            wanted,
            thread,
            #[cfg(test)]
            _outbox: None,
        }
    }

    /// Opens a document; the column reads no size at the open and every size in later idle steps, Quick Look its first pages' sizes before its first render.
    pub fn open(&self, path: PathBuf, continuous: bool) -> DocId {
        let doc = self.next.get() + 1;
        self.next.set(doc);
        self.send(Job::Open {
            doc,
            path,
            continuous,
        });
        doc
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    /// The pages of `doc` still wanted; a queued render of that document not among them is skipped.
    pub fn want(&self, doc: DocId, pages: Vec<(usize, u32)>) {
        if let Ok(mut wanted) = self.wanted.lock() {
            *wanted = (doc, pages);
        }
    }

    pub fn render(&self, doc: DocId, page: usize, width: u32) {
        self.send(Job::Render { doc, page, width });
    }

    pub(super) fn text(&self, doc: DocId, page: usize) {
        self.send(Job::Text { doc, page });
    }

    pub fn close(&self, doc: DocId) {
        self.send(Job::Close { doc });
    }
}

mod worker;
use worker::work;
