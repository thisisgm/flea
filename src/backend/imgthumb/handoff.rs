use super::link::{image_worker_shape, ImageWorkerLink};
use super::{ImageFormat, PackReply, RAW_PACK_FLAG};
use crate::backend::child::Ran;
use crate::backend::rawpreview;
use crate::backend::thumbcache::uri_for;
use crate::backend::thumbs::{
    discard, publish_if, record_failure_if, source::Source, Job, Outcome, Tables, JOB_TIMEOUT,
    THUMB_SIZE,
};
use crate::backend::thumbspec::{embeds_jpeg, Spec, IIQ_MIME};
use crate::backend::thumbwrite::{exclusive_temp, write_stamped_png};
use flea::rawthumb;
use std::fs;
use std::path::Path;

pub(crate) struct Request<'a> {
    pub abs: &'a Path,
    pub temp: &'a Path,
    pub key_uri: &'a str,
    pub mtime: i64,
    pub final_path: &'a Path,
    pub source: Option<&'a Source<'a>>,
}

pub(crate) enum Dispatch {
    Done(Outcome),
    WorkerReply(Option<Ran>),
    Unavailable,
    BadFile,
}

// Routes standard image specs (and extracted camera RAW JPEGs) to the persistent image worker first.
pub(crate) fn image_route(tables: &Tables, spec: &Spec, mime: &str) -> Option<ImageFormat> {
    let canonical = tables.aliases.canonical(mime);
    let effective =
        if tables.specs.raw_route(mime, &tables.aliases).is_some() && canonical != IIQ_MIME {
            "image/jpeg"
        } else {
            canonical
        };
    image_worker_shape(spec, effective)
}

pub(in crate::backend) fn fallback_format(mime: &str) -> Option<ImageFormat> {
    super::routes::fallback_format(mime)
}

// Native formats run before any external thumbnailer declares the same MIME type.
pub(in crate::backend) fn native_priority_format(canonical_mime: &str) -> Option<ImageFormat> {
    matches!(
        canonical_mime,
        "image/vnd.dxf" | "application/dxf" | "image/x-dxf" | "application/x-dxf"
    )
    .then_some(ImageFormat::Dxf)
}

pub(in crate::backend) fn native_priority_mime(name: &str) -> Option<&'static str> {
    let shown = flea::bytename::display(name);
    let text: &str = &shown;
    let base = text.rsplit('/').next().unwrap_or(text);
    let (stem, extension) = base.rsplit_once('.')?;
    (!stem.is_empty() && extension.eq_ignore_ascii_case("dxf")).then_some("image/vnd.dxf")
}

pub(in crate::backend) fn fallback_mime(name: &str) -> Option<&'static str> {
    super::routes::fallback_mime(name)
}

// A camera RAW no installed thumbnailer takes is decoded from the JPEG copied into raw_dir.
pub(in crate::backend) fn run_fallback(tables: &Tables, job: &mut Job, raw_dir: &Path) -> Outcome {
    if let Some(format) = fallback_format(tables.aliases.canonical(&job.mime)) {
        return run_native(tables, job, format);
    }
    if !embeds_jpeg(&job.mime, &tables.aliases) {
        return Outcome::Failed;
    }
    with_worker(tables, |worker| {
        run_native_with(tables, job, ImageFormat::Jpeg, worker, Some(raw_dir))
    })
}

pub(in crate::backend) fn run_native(
    tables: &Tables,
    job: &mut Job,
    format: ImageFormat,
) -> Outcome {
    with_worker(tables, |worker| {
        run_native_with(tables, job, format, worker, None)
    })
}

fn with_worker(tables: &Tables, run: impl FnOnce(&ImageWorkerLink) -> Outcome) -> Outcome {
    match &tables.worker {
        Some(link) => run(link.image()),
        None => run(&ImageWorkerLink::new()),
    }
}

#[cfg(test)]
fn run_fallback_with(tables: &Tables, job: &mut Job, worker: &ImageWorkerLink) -> Outcome {
    let Some(format) = fallback_format(tables.aliases.canonical(&job.mime)) else {
        return Outcome::Failed;
    };
    run_native_with(tables, job, format, worker, None)
}

fn run_native_with(
    tables: &Tables,
    job: &mut Job,
    format: ImageFormat,
    worker: &ImageWorkerLink,
    raw_dir: Option<&Path>,
) -> Outcome {
    let Some(source) = Source::capture(&job.path, job.mtime) else {
        return Outcome::Failed;
    };
    let uri = uri_for(&job.path);
    let dest = tables
        .cache
        .large_path_for(&uri, job.trash_identity.as_deref());
    let Some(dir) = dest.parent() else {
        return Outcome::Failed;
    };
    if !crate::cachewrite::allowed(&dest) || fs::create_dir_all(dir).is_err() {
        return Outcome::Failed;
    }
    // A RAW with no preview fails unmarked, as it does with a thumbnailer installed.
    let embedded = match raw_dir {
        Some(raw_dir) => match rawpreview::ensure_for_thumb_in(raw_dir, &job.path, THUMB_SIZE) {
            Some(copy) => Some(copy),
            None => return Outcome::Failed,
        },
        None => None,
    };
    let Some(temp) = exclusive_temp(dir) else {
        return Outcome::Failed;
    };
    let request = Request {
        abs: embedded.as_ref().map_or(source.abs.as_path(), rawpreview::ThumbInput::path),
        temp: &temp,
        key_uri: &uri,
        mtime: job.mtime,
        final_path: &dest,
        source: Some(&source),
    };
    if let Some(trace) = job.trace.as_mut() {
        trace.spawned = trace.at.elapsed();
    }
    let dispatch = match run_and_publish(worker, &request, format) {
        Dispatch::Unavailable => match request.decode(worker, &temp, format.as_byte()) {
            Ok(PackReply::Succeeded) => {
                Dispatch::Done(publish_if(&temp, &uri, job.mtime, dest, || {
                    source.current()
                }))
            }
            Ok(PackReply::BadFile) => Dispatch::BadFile,
            _ => Dispatch::WorkerReply(None),
        },
        dispatch => dispatch,
    };
    let result = match dispatch {
        Dispatch::Done(outcome) => outcome,
        Dispatch::BadFile => {
            record_failure_if(
                &tables.cache,
                &uri,
                job.mtime,
                tables.specs.fingerprint(),
                job.trash_identity.as_deref(),
                || source.current(),
            );
            discard(&temp)
        }
        _ => discard(&temp),
    };
    if let Some(trace) = job.trace.as_mut() {
        trace.exited = trace.at.elapsed();
    }
    result
}

impl Request<'_> {
    fn decode(
        &self,
        worker: &ImageWorkerLink,
        output: &Path,
        format: u8,
    ) -> Result<PackReply, Ran> {
        worker.generate_job(
            self.abs,
            output,
            THUMB_SIZE,
            format,
            JOB_TIMEOUT,
            // An extracted JPEG is not the named file; current() still guards the RAW before publishing.
            self.source.filter(|source| source.abs == self.abs),
        )
    }

    pub(crate) fn generate(&self, worker: &ImageWorkerLink, format: ImageFormat) -> Option<Ran> {
        worker.generate(self.abs, self.temp, THUMB_SIZE, format, JOB_TIMEOUT)
    }
}

pub(crate) fn run_and_publish(
    worker: &ImageWorkerLink,
    req: &Request<'_>,
    format: ImageFormat,
) -> Dispatch {
    if worker.is_gone() {
        return Dispatch::WorkerReply(None);
    }
    let Some(pak_temp) = rawthumb::exclusive_pak_temp() else {
        return Dispatch::Unavailable;
    };
    let reply = req.decode(worker, &pak_temp, format.as_byte() | RAW_PACK_FLAG);
    let packed = if matches!(reply, Ok(PackReply::Succeeded)) {
        rawthumb::read_pak_file(&pak_temp)
    } else {
        None
    };
    let _ = fs::remove_file(&pak_temp);
    match reply {
        Ok(PackReply::Succeeded) => {}
        Ok(PackReply::NoSpace) => {
            rawthumb::reclaim_pressure();
            return Dispatch::Unavailable;
        }
        Ok(PackReply::BadFile) => return Dispatch::BadFile,
        Ok(PackReply::Refused | PackReply::NoCodec | PackReply::Gone) => {
            return Dispatch::WorkerReply(None)
        }
        Err(ran) => return Dispatch::WorkerReply(Some(ran)),
    }
    let Some((w, h, bgra, png)) = packed.as_deref().and_then(rawthumb::unpack_pak) else {
        return Dispatch::WorkerReply(Some(Ran::NotStarted));
    };
    if crate::cachewrite::require(req.final_path).is_err()
        || write_stamped_png(req.temp, png, req.key_uri, req.mtime).is_err()
    {
        return Dispatch::Done(discard(req.temp));
    }
    let meta = fs::metadata(req.temp);
    if !req.source.is_none_or(Source::current) || fs::rename(req.temp, req.final_path).is_err() {
        return Dispatch::Done(discard(req.temp));
    }
    if let Ok(meta) = meta {
        rawthumb::publish_raw(req.final_path, &meta, w, h, bgra);
    }
    Dispatch::Done(Outcome::Ready(req.final_path.to_path_buf()))
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "fallback_tests.rs"]
mod fallback_tests;

#[cfg(test)]
#[path = "native_image_tests.rs"]
mod native_image_tests;
