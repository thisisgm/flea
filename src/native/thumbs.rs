//! The thumbnail queue: a disk cache first, then a few drawing threads that sleep until asked.
use super::platform::{Bitmap, Os, Platform};
use super::wire::Out;
use crate::json::escape;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

const EDGE: u32 = 256;
const MAX_QUEUED: usize = 192;
/// Idle thumbnail workers exit after this long, freeing their thread stacks, COM apartments, and GDI DCs.
const IDLE_RETIRE: Duration = Duration::from_secs(30);
const DRAWN: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "tif", "tiff", "heic", "heif", "avif",
    "svg", "psd", "qoi", "tga", "hdr", "cr2", "nef", "arw", "dng", "mp4", "mkv", "webm", "mov",
    "avi", "wmv", "m4v", "pdf", "docx", "xlsx", "pptx",
];

pub fn drawable(name: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str());
    ext.is_some_and(|ext| DRAWN.iter().any(|known| known.eq_ignore_ascii_case(ext)))
}

#[derive(Clone)]
pub struct Tag {
    pub token: String,
    pub path: String,
    pub listing: u64,
}

#[derive(Clone)]
pub struct Request {
    pub row: usize,
    /// A Trash row answers under another name and is not part of the listing.
    pub trash: bool,
    pub path: PathBuf,
    pub mtime: i64,
    pub size: u64,
    pub cache_only: bool,
    pub refresh: bool,
    pub tag: Option<Tag>,
    pub started: Instant,
}

impl Request {
    pub fn reply(&self, file: &str) -> String {
        if self.trash {
            return trash_reply(self.row, file);
        }
        reply(self.row, file, self.started, self.tag.as_ref())
    }

    fn cached(&self, dir: &Path) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(self.path.as_os_str().as_encoded_bytes());
        hasher.update(b"|");
        hasher.update(self.mtime.to_le_bytes());
        hasher.update(self.size.to_le_bytes());
        let name: String = hasher.finalize()[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        dir.join(name + ".png")
    }
}

pub fn trash_reply(id: usize, file: &str) -> String {
    format!(
        r#"{{"t":"trashthumbed","id":{id},"file":"{}"}}"#,
        escape(file)
    )
}

pub fn reply(row: usize, file: &str, started: Instant, tag: Option<&Tag>) -> String {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let tag = tag.map_or_else(String::new, |tag| {
        format!(
            r#","thumbToken":"{}","thumbPath":"{}","thumbListing":{}"#,
            escape(&tag.token),
            escape(&tag.path),
            tag.listing
        )
    });
    format!(
        r#"{{"t":"thumbed","row":{row},"file":"{}","ms":{ms:.3}{tag}}}"#,
        escape(file)
    )
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<(u64, Request)>,
    /// Rows cancelled while a thread was already drawing them.
    dropped: Vec<usize>,
    live: usize,
    next_id: u64,
    closed: bool,
}

struct Shared {
    generation: AtomicU64,
    queue: Mutex<Queue>,
    wake: Condvar,
    dir: PathBuf,
    out: Out,
}

pub struct Pool {
    shared: Arc<Shared>,
    dir_ready: Mutex<bool>,
}

impl Shared {
    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        let thread = Os::thumb_thread();
        loop {
            let mut queue = self.queue();
            let (generation, job) = loop {
                if queue.closed {
                    queue.live = queue.live.saturating_sub(1);
                    return;
                }
                match queue.jobs.pop_front() {
                    Some(job) => break job,
                    None => {
                        let (next, waited) = self
                            .wake
                            .wait_timeout(queue, IDLE_RETIRE)
                            .unwrap_or_else(PoisonError::into_inner);
                        queue = next;
                        if waited.timed_out() && queue.jobs.is_empty() {
                            queue.live = queue.live.saturating_sub(1);
                            return;
                        }
                    }
                }
            };
            drop(queue);
            let cached = job.cached(&self.dir);
            let drawn = (!job.refresh && cached.is_file())
                || (!job.cache_only
                    && Os::thumbnail(&thread, &job.path, EDGE)
                        .is_some_and(|b| store(&b, &cached).is_ok()));
            let wanted = generation == self.generation.load(Ordering::Acquire)
                && !self.queue().dropped.contains(&job.row);
            if job.trash || wanted {
                self.out.line(job.reply(&if drawn {
                    Os::to_wire(&cached)
                } else {
                    String::new()
                }));
            }
        }
    }
}

/// Written beside its final name and renamed, so a reader never opens half a picture.
fn store(bitmap: &Bitmap, path: &Path) -> io::Result<()> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("tmp-{}-{serial}", std::process::id()));
    let written = File::create(&temp).and_then(|file| {
        let mut encoder = png::Encoder::new(BufWriter::new(file), bitmap.width, bitmap.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&bitmap.rgba)?;
        writer.finish()?;
        Ok(())
    });
    written
        .and_then(|()| fs::rename(&temp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })
}

impl Pool {
    pub fn new(out: Out) -> Self {
        let dir = crate::userfile::cache_home()
            .join("flea")
            .join("thumbnails")
            .join("large");
        Self {
            shared: Arc::new(Shared {
                generation: AtomicU64::new(1),
                queue: Mutex::default(),
                wake: Condvar::new(),
                dir,
                out,
            }),
            dir_ready: Mutex::new(false),
        }
    }

    /// Forgets every listing row still waiting, for a new listing. Trash rows are not the listing's.
    pub fn reset(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        let mut queue = self.shared.queue();
        queue.jobs.retain(|(_, job)| job.trash);
        queue.dropped.clear();
    }

    pub fn cancel(&self, rows: &[usize]) {
        let mut queue = self.shared.queue();
        queue
            .jobs
            .retain(|(_, job)| job.trash || !rows.contains(&job.row));
        queue.dropped.extend(rows);
    }

    pub fn close(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared.queue().closed = true;
        self.shared.wake.notify_all();
    }

    /// Every lookup, cached or not, happens on the pool, so a screenful of pictures never holds up a request.
    pub fn submit(&self, requests: Vec<Request>) {
        if requests.is_empty() {
            return;
        }
        {
            let mut ready = self
                .dir_ready
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !*ready {
                let _ = fs::create_dir_all(&self.shared.dir);
                *ready = true;
            }
        }
        let max_threads = std::thread::available_parallelism()
            .map_or(3, |n| n.get() / 2)
            .clamp(2, 4);
        let generation = self.shared.generation.load(Ordering::Acquire);
        let mut queue = self.shared.queue();
        for request in requests {
            queue.dropped.retain(|&row| row != request.row);
            if queue.jobs.len() >= MAX_QUEUED {
                queue.jobs.pop_front();
            }
            queue.jobs.push_back((generation, request));
        }
        let need = queue.jobs.len().min(max_threads).saturating_sub(queue.live);
        for _ in 0..need {
            queue.live += 1;
            let id = queue.next_id;
            queue.next_id += 1;
            let shared = Arc::clone(&self.shared);
            if std::thread::Builder::new()
                .name(format!("flea-thumb-{id}"))
                .spawn(move || shared.work())
                .is_err()
            {
                queue.live = queue.live.saturating_sub(1);
                break;
            }
        }
        drop(queue);
        self.shared.wake.notify_all();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.close();
    }
}
