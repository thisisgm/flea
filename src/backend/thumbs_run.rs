use super::{model, record_failure_for, Job, Outcome, Tables, JOB_TIMEOUT, THUMB_SIZE};
use crate::backend::child::{run_with_timeout, Ran};
use crate::backend::imgthumb::handoff::{self, image_route, Dispatch, Request};
use crate::backend::thumbargv::argv;
use crate::backend::mountinfo::MountTable;
use crate::backend::thumbcache::{uri_for, Hit};
use crate::backend::thumbreq::identity::{self, TargetStat};
use crate::backend::thumbwrite::{exclusive_temp, memory::Memory, stamp, write_stamped_png};
use crate::backend::workerlink::worker_shape;
use crate::backend::{appicon, iomount, rawpreview, sandbox, thumbbind};
use flea::rawthumb::MAX_PNG_BYTES;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

// Resolves a deferred remote link target on the pool thread before checking cache or decoding.
pub(crate) fn run_job(tables: &Tables, job: &mut Job) -> Outcome {
    let target = job.replies.as_ref().map_or(TargetStat::Known, identity::target_stat);
    if target == TargetStat::Known {
        return run_one(tables, job);
    }
    let owned = job.path.clone();
    let table = iomount::mount_table().unwrap_or_else(|_| MountTable::empty());
    let stat = iomount::call_in(&job.path, &table, "thumb", move || std::fs::metadata(&owned).ok());
    let target_mtime = match stat {
        Ok(Some(meta)) if meta.is_file() => meta.mtime(),
        _ => return Outcome::Failed,
    };
    match tables.cache.lookup(&job.path, target_mtime, tables.specs.fingerprint()) {
        Hit::Ready(file) if target != TargetStat::Refresh => return Outcome::Ready(file),
        Hit::Failed => return Outcome::Failed,
        _ if target == TargetStat::CacheOnly => return Outcome::Failed,
        _ => {}
    }
    // The reply is matched by the mtime the row was queued with.
    let queued = std::mem::replace(&mut job.mtime, target_mtime);
    let outcome = run_one(tables, job);
    job.mtime = queued;
    outcome
}

// pub(crate) so the shelf can run one job in its own thread: a bar widget has no listing and no pool.
pub(crate) fn run_one(tables: &Tables, job: &mut Job) -> Outcome {
    run_one_in(tables, job, &rawpreview::cache_dir())
}

// The copies of a camera RAW's embedded JPEG live in raw_dir, which a test points at its sandbox instead of the user's cache.
pub(crate) fn run_one_in(tables: &Tables, job: &mut Job, raw_dir: &Path) -> Outcome {
    if job.mime == model::MIME {
        return model::run(tables, job);
    }
    if let Some(format) = handoff::native_priority_format(tables.aliases.canonical(&job.mime)) {
        return handoff::run_native(tables, job, format);
    }
    let spec = match tables.specs.for_mime(&job.mime, &tables.aliases) {
        Some(s) => s,
        None => return handoff::run_fallback(tables, job, raw_dir),
    };
    if appicon::is_route(spec) {
        return appicon::run(tables, job);
    }
    // The cache key is the URI of the path the user named, because that is the key every other application on the box looks under; see AGENTS.md "Thumbnail cache".
    let key_uri = uri_for(&job.path);
    let final_path = tables
        .cache
        .large_path_for(&key_uri, job.trash_identity.as_deref());
    // Checked before the thumbnailer runs, so a document this cache cannot replace costs no child; publish checks again.
    if !crate::cachewrite::allowed(&final_path) {
        return Outcome::Failed;
    }
    // A RAW that holds no preview fails here, unmarked, because the walk is cheap and an unwritable cache may be the cause; a TIFF over the decode budget fails here marked, with no helper spawned.
    let input = match input_for(tables, job, raw_dir) {
        Some(p) => p,
        None => return Outcome::Failed,
    };
    let dir = match final_path.parent() {
        Some(d) => d.to_path_buf(),
        None => return Outcome::Failed,
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return Outcome::Failed;
    }
    let temp = match exclusive_temp(&dir) {
        Some(t) => t,
        None => return Outcome::Failed,
    };
    // corner: an input that will not canonicalise is not recorded in fail/, because a vanished file is not a broken one; see AGENTS.md "Thumbnail pool".
    let (abs, inner) = match argv(spec, input.path(), &temp, THUMB_SIZE) {
        Some(a) => a,
        None => return discard(&temp),
    };
    if let Some(t) = job.trace.as_mut() {
        t.spawned = t.at.elapsed();
    }
    // A video the pre-linked worker can take goes there first; a cancelled job ends here, and anything else it does not finish runs the exec path as before.
    let memory = worker_shape(spec).and_then(|film_strip| Some((film_strip, Memory::new()?)));
    let by_worker = match (&tables.worker, &memory) {
        (Some(worker), Some((film_strip, memory))) => match worker.generate_into(
            &abs,
            memory.file(),
            THUMB_SIZE,
            *film_strip,
            JOB_TIMEOUT,
            job.replies.as_ref(),
        ) {
            // A cancel that raced the verdict still wins: nothing is published, marked or retried.
            Ok(result) if !job.replies.as_ref().is_some_and(identity::finish_video) => result,
            _ => {
                discard(&temp);
                return Outcome::Cancelled;
            }
        },
        _ => None,
    };
    // Only a finished video left its PNG in memory; every other route wrote the temp itself.
    let png = match (&by_worker, memory) {
        (Some(Ran::Succeeded), Some((_, memory))) => match memory.into_png(MAX_PNG_BYTES) {
            Ok(png) => Some(png),
            Err(_) => return discard(&temp),
        },
        _ => None,
    };
    let by_worker = match by_worker {
        Some(ran) => Some(ran),
        None => match (&tables.worker, image_route(tables, spec, &job.mime)) {
            (Some(worker), Some(format)) => {
                let request = Request {
                    abs: &abs,
                    temp: &temp,
                    key_uri: &key_uri,
                    mtime: job.mtime,
                    final_path: &final_path,
                    source: None,
                };
                match handoff::run_and_publish(worker.image(), &request, format) {
                    Dispatch::WorkerReply(ran) => ran,
                    Dispatch::BadFile => None,
                    Dispatch::Unavailable => request.generate(worker.image(), format),
                    Dispatch::Done(outcome) => {
                        if let Some(t) = job.trace.as_mut() {
                            t.exited = t.at.elapsed();
                        }
                        return outcome;
                    }
                }
            }
            _ => None,
        },
    };
    let ran = match by_worker {
        Some(ran) => ran,
        None => {
            // corner: a missing bwrap or prlimit, or a program the jail cannot bind safely, fails the job closed and records nothing, because neither is a broken file; see AGENTS.md "Thumbnail sandbox".
            if !sandbox::available() {
                return discard(&temp);
            }
            // corner: a thumbnailer that wrote then renamed would fail against this file bind, and only glycin and ffmpegthumbnailer were probed; see AGENTS.md "Thumbnail pool".
            let Some(full) = thumbbind::wrap(&inner, &abs, &temp) else {
                return discard(&temp);
            };
            run_with_timeout(&full, JOB_TIMEOUT)
        }
    };
    if let Some(t) = job.trace.as_mut() {
        t.exited = t.at.elapsed();
    }
    let wrote = || match &png {
        Some(png) => !png.is_empty(),
        None => wrote_something(&temp),
    };
    if matches!(ran, Ran::Succeeded) && wrote() {
    } else if records_marker(&ran, super::super::extclass::classify(&job.path)) {
        // corner: glycin exits 0 on bytes it cannot decode, so an empty output is the decoder's verdict on the file; see AGENTS.md "Thumbnail pool".
        record_failure_for(
            &tables.cache,
            &key_uri,
            job.mtime,
            tables.specs.fingerprint(),
            job.trash_identity.as_deref(),
        );
        return discard(&temp);
    } else {
        // corner: a child that never started is the machine's fault, not the file's, so it is not recorded in fail/; see AGENTS.md "Thumbnail pool".
        return discard(&temp);
    }
    match png {
        Some(png) => publish_written(&temp, final_path, || {
            write_stamped_png(&temp, &png, &key_uri, job.mtime)
        }),
        None => publish(&temp, &key_uri, job.mtime, final_path),
    }
}

// The child wrote a bare PNG, so the spec's own metadata is added before the file is published.
pub(crate) fn publish(temp: &Path, key_uri: &str, mtime: i64, final_path: PathBuf) -> Outcome {
    publish_if(temp, key_uri, mtime, final_path, || true)
}

pub(crate) fn publish_if(
    temp: &Path,
    key_uri: &str,
    mtime: i64,
    final_path: PathBuf,
    current: impl FnOnce() -> bool,
) -> Outcome {
    publish_written(temp, final_path, || {
        stamp(temp, key_uri, mtime)?;
        current().then_some(()).ok_or_else(|| {
            std::io::Error::other("a newer version replaced this thumbnail's source")
        })
    })
}

// `write` leaves the finished entry in the temp, which is then moved into its place in the cache.
fn publish_written(
    temp: &Path,
    final_path: PathBuf,
    write: impl FnOnce() -> std::io::Result<()>,
) -> Outcome {
    if crate::cachewrite::require(&final_path).is_err()
        || write().is_err()
        || std::fs::rename(temp, &final_path).is_err()
    {
        return discard(temp);
    }
    Outcome::Ready(final_path)
}

// What the thumbnailer is handed: a camera RAW's embedded JPEG, copied out once per file version, or the file itself unless it is a TIFF over budget.
pub(crate) fn input_for(tables: &Tables, job: &Job, raw_dir: &Path) -> Option<rawpreview::ThumbInput> {
    match tables.specs.raw_route(&job.mime, &tables.aliases) {
        Some(_) if tables.aliases.canonical(&job.mime) == super::super::thumbspec::IIQ_MIME => {
            super::super::tiffbudget::admit(tables, job).then(|| rawpreview::ThumbInput::borrowed(job.path.clone()))
        }
        Some(_) => rawpreview::ensure_for_thumb_in(raw_dir, &job.path, THUMB_SIZE),
        None => super::super::tiffbudget::admit(tables, job).then(|| rawpreview::ThumbInput::borrowed(job.path.clone())),
    }
}

// A timeout on a non-local file records nothing, so a slow share never stays broken.
pub(crate) fn records_marker(ran: &Ran, class: &str) -> bool {
    match ran {
        Ran::Succeeded | Ran::Failed => true,
        Ran::TimedOut => class.is_empty(),
        Ran::NotStarted => false,
    }
}

// A decoder that ran to completion and left an empty file has judged these bytes, which is exactly what a fail marker records.
pub(crate) fn wrote_something(temp: &Path) -> bool {
    std::fs::metadata(temp)
        .map(|m| m.len() > 0)
        .unwrap_or(false)
}

// Every failing path drops its own temp; the one path that cannot is a worker abandoned at exit, which run.rs sweeps by pid.
pub(crate) fn discard(temp: &Path) -> Outcome {
    let _ = std::fs::remove_file(temp);
    Outcome::Failed
}
