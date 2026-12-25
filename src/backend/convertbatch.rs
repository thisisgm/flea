// Multi-image, PDF-page and office export jobs, published beside the source without replacement.
use super::{
    archivework::Work,
    opsreq::OpMsg,
    pagerange::Pages,
    printconvert::{self, Kind},
    printtool,
    undo::{ItemIdentity, Step},
};
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc,
};

pub const PDF_DPI: u32 = 150;
const PROGRESS_TOTAL: usize = 100;
const CONVERSION_PROGRESS: usize = PROGRESS_TOTAL / 2;

#[path = "convertbatch_commands.rs"]
mod commands;
#[path = "convertbatch_joined.rs"]
mod joined;
#[path = "convertbatch_pool.rs"]
mod pool;
use commands::image_outputs;
pub(crate) use commands::{finished, progress};
pub use commands::{image_argv, pdf_argv, Ask};

// A staged result, the name it publishes under and the file it was made from.
type Staged = (PathBuf, PathBuf, PathBuf);

// A taken name is stepped past at publish, so only a name that cannot be read refuses before a tool runs.
fn taken(path: &Path, cancel: &AtomicBool) -> Result<bool, String> {
    match printtool::asked(path, cancel, |path| path.symlink_metadata())? {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(crate::error::io_message(&e)),
        Ok(_) => Ok(true),
    }
}

// Combine names its own output, so a taken name refuses there.
pub(crate) fn vacant(path: &Path, cancel: &AtomicBool) -> Result<(), String> {
    match taken(path, cancel)? {
        true => Err(format!(
            "{} already exists",
            path.file_name().unwrap_or_default().to_string_lossy()
        )),
        false => Ok(()),
    }
}

fn destination(source: &Path, name: String, collision_suffix: bool, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let parent = source.parent().ok_or("the source has no parent folder")?;
    let mut output = parent.join(name);
    if collision_suffix && taken(&output, cancel)? {
        output = parent.join(printconvert::page_fallback(&output));
    }
    taken(&output, cancel)?;
    Ok(output)
}

// A taken output lands under Duplicate's next free copy name; the no-replace rename passes over one taken meanwhile too.
fn land(made: &Path, dest: &Path, cancel: &AtomicBool) -> Result<PathBuf, String> {
    for n in 0..=printconvert::COPY_TRIES {
        let target = printconvert::copy_path(dest, n)
            .ok_or("that name is taken and no copy name can be made from it")?;
        if taken(&target, cancel)? {
            continue;
        }
        match printtool::publish(made, &target, cancel) {
            Err(msg) if msg == "already exists" => {}
            outcome => return outcome.map(|()| target),
        }
    }
    Err(format!(
        "every copy name for {} is already taken",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ))
}

// Undo checks only the output's identity, taken as it lands, so a source moved or deleted meanwhile still journals it.
fn step(from: &Path, to: &Path) -> Option<Step> {
    let created = ItemIdentity::inspect(to).ok()?;
    let source = ItemIdentity::inspect(from).unwrap_or_else(|_| created.clone());
    Some(super::undo::copied_as(from, to, source, created))
}

pub(crate) fn staged_inputs(paths: &[PathBuf], work: &Work, cancel: &AtomicBool) -> Result<Vec<PathBuf>, String> {
    paths
        .iter()
        .enumerate()
        .map(|(n, path)| pool::stage_one(n, path, &work.dir, &|| cancel.load(Ordering::Relaxed)))
        .collect()
}

pub(crate) fn image_results(
    output: &Path,
    dest: &Path,
    source: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let parent = output
        .parent()
        .ok_or("the staged output has no parent folder")?;
    let prefix = format!(
        "{}-",
        output.file_stem().unwrap_or_default().to_string_lossy()
    );
    let format = printconvert::extension(output);
    let suffix = format!(".{format}");
    let mut pages = Vec::new();
    for entry in std::fs::read_dir(parent).map_err(|e| crate::error::io_message(&e))? {
        let entry = entry.map_err(|e| crate::error::io_message(&e))?;
        let name = entry.file_name();
        // ImageMagick numbered output sample: output-0-2.png
        let Some(scene) = name
            .to_str()
            .and_then(|n| n.strip_prefix(&prefix))
            .and_then(|n| n.strip_suffix(&suffix))
        else {
            continue;
        };
        if scene.is_empty() || !scene.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let scene: usize = scene
            .parse()
            .map_err(|_| "the converter returned an invalid page number")?;
        pages.push((scene, entry.path()));
        if pages.len() > super::pagerange::MAX_PAGES as usize {
            return Err("The converter returned too many pages.".into());
        }
    }
    if output.symlink_metadata().is_ok() {
        if !pages.is_empty() {
            return Err("the converter returned conflicting output files".into());
        }
        return Ok(vec![(output.to_path_buf(), dest.to_path_buf())]);
    }
    if pages.is_empty() {
        return Err("the converter wrote nothing".into());
    }
    pages.sort_unstable_by_key(|(scene, _)| *scene);
    if pages.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err("the converter returned a repeated page number".into());
    }
    pages
        .into_iter()
        .enumerate()
        .map(|(n, (_, staged))| {
            let name = printconvert::page_name(dest, (n + 1) as u32, &format);
            Ok((staged, destination(source, name, false, cancel)?))
        })
        .collect()
}

fn convert_images(
    ask: &Ask,
    join_tools: Option<joined::Tools>,
    work: &mut Work,
    cancel: &AtomicBool,
    id: usize,
    tx: &Sender<OpMsg>,
) -> Result<Vec<Staged>, String> {
    let outputs = image_outputs(ask, cancel)?;
    let count = outputs.len();
    let combined = ask.combine && ask.format == "pdf";
    if let Some(tools) = join_tools {
        return joined::convert(ask, &outputs[0], &tools, work, cancel, id, tx);
    }
    let (inputs, per_item) = if combined || count <= 1 {
        (staged_inputs(&ask.paths, work, cancel)?, 0)
    } else {
        pool::stage_many(&ask.paths, &work.dir, cancel)?
    };
    let (workers, threads) = pool::image_slots(&ask.format, count, per_item);
    let strip = ask.strip && ask.format != "pdf";
    let prog = pool::Progress::new(tx, id, ask.request_id, count);
    if let Some(first) = outputs.first() {
        prog.start(first);
    }
    let lingering = AtomicBool::new(false);
    let batches = pool::run_all(count, workers, cancel, |n, stop| {
        let output = work.dir.join(format!("output-{n}.{}", ask.format));
        let sources = if combined {
            &inputs[..]
        } else {
            &inputs[n..n + 1]
        };
        let args = image_argv(sources, &output, strip);
        printtool::boxed_slot(args, &work.dir, stop, threads, &lingering)?;
        let made = image_results(&output, &outputs[n], &ask.paths[n], cancel)?
            .into_iter()
            .map(|(made, dest)| (made, dest, ask.paths[n].clone()))
            .collect::<Vec<_>>();
        prog.step(&outputs[n]);
        Ok(made)
    });
    if lingering.load(Ordering::Relaxed) {
        work.keep();
    }
    Ok(batches?.into_iter().flatten().collect())
}

// pdfinfo sample: Pages:           3
fn pdf_pages(info: &str) -> Option<u32> {
    info.lines()
        .find_map(|line| line.strip_prefix("Pages:").and_then(|s| s.trim().parse().ok()))
}

fn convert_pdf(
    ask: &Ask,
    work: &mut Work,
    cancel: &AtomicBool,
    id: usize,
    tx: &Sender<OpMsg>,
) -> Result<Vec<Staged>, String> {
    let input = work.dir.join("input.pdf");
    printtool::stage(&ask.paths[0], &input, &|| cancel.load(Ordering::Relaxed))?;
    let info = printtool::boxed(
        vec![
            "pdfinfo".into(),
            "--".into(),
            input.exact_text().into_owned(),
        ],
        work,
        cancel,
    )?;
    let count = pdf_pages(&info).ok_or("the PDF page count could not be read")?;
    let pages = Pages::parse(&ask.pages)?.selected(count)?;
    let outputs = pages
        .iter()
        .map(|page| {
            destination(
                &ask.paths[0],
                printconvert::page_name(&ask.paths[0], *page, &ask.format),
                true,
                cancel,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let workers = pool::workers_for(pages.len(), pool::PDF_PAGE_BYTES);
    let threads = printtool::Threads::beside(workers);
    let prog = pool::Progress::new(tx, id, ask.request_id, pages.len());
    if let Some(first) = outputs.first() {
        prog.start(first);
    }
    let lingering = AtomicBool::new(false);
    let rendered = pool::run_all(pages.len(), workers, cancel, |n, stop| {
        let page = pages[n];
        let prefix = work.dir.join(format!("page-{page}"));
        let args = pdf_argv(&input, &prefix, page, &ask.format);
        printtool::boxed_slot(args, &work.dir, stop, threads, &lingering)?;
        let made = prefix.with_extension(match ask.format.as_str() {
            "webp" => "png",
            "tiff" => "tif",
            format => format,
        });
        let output = if ask.format == "webp" {
            let webp = prefix.with_extension("webp");
            let args = image_argv(&[made], &webp, false);
            printtool::boxed_slot(args, &work.dir, stop, threads, &lingering)?;
            webp
        } else {
            made
        };
        prog.step(&outputs[n]);
        Ok(output)
    });
    if lingering.load(Ordering::Relaxed) {
        work.keep();
    }
    Ok(rendered?
        .into_iter()
        .zip(outputs)
        .map(|(output, dest)| (output, dest, ask.paths[0].clone()))
        .collect())
}

fn convert_office(ask: &Ask, work: &Work, cancel: Arc<AtomicBool>) -> Result<Vec<Staged>, String> {
    let dest = destination(
        &ask.paths[0],
        printconvert::converted_name(&ask.paths[0], "pdf"),
        false,
        &cancel,
    )?;
    let cached = super::officepdf::cached_pdf(&ask.paths[0], Arc::clone(&cancel))?;
    let output = work.dir.join("output.pdf");
    printtool::stage(&cached, &output, &|| cancel.load(Ordering::Relaxed))?;
    Ok(vec![(output, dest, ask.paths[0].clone())])
}

pub fn run(
    ask: Ask,
    sources: printtool::Sources<'_>,
    id: usize,
    cancel: Arc<AtomicBool>,
    tx: &Sender<OpMsg>,
) -> (String, Vec<Step>) {
    let mut published = Vec::new();
    let mut journalled = Vec::new();
    let outcome = (|| {
        let kinds = sources.kinds(&ask.paths, &cancel)?;
        if !printconvert::can_convert(&kinds) {
            return Err("Select images, one PDF or one office document to convert.".into());
        }
        if !kinds[0].formats().contains(&ask.format.as_str()) {
            return Err("Choose a supported output format.".into());
        }
        Pages::parse(&ask.pages)?;
        let parent = ask.paths[0]
            .parent()
            .ok_or("the source has no parent folder")?;
        if ask.paths.iter().any(|p| p.parent() != Some(parent)) {
            return Err("The selected files must be in one folder.".into());
        }
        let leaf = ask.paths[0]
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let join_tools = (kinds[0] == Kind::Image && ask.combine && ask.format == "pdf" && ask.paths.len() > 1)
            .then(joined::resolve)
            .flatten();
        // Joined PDF holds inputs, page PDFs and output together (3x); other jobs hold inputs and outputs (2x).
        let mut work =
            super::archivework::workhome::work_local_if_remote(parent, "convert", "convert", &leaf, || {
                joined::stage_bytes(&ask.paths, join_tools.is_some(), &cancel)
            })
            .map_err(|e| e.msg)?;
        let staged = match kinds[0] {
            Kind::Image => convert_images(&ask, join_tools, &mut work, &cancel, id, tx)?,
            Kind::Pdf => convert_pdf(&ask, &mut work, &cancel, id, tx)?,
            Kind::Office => convert_office(&ask, &work, Arc::clone(&cancel))?,
            _ => unreachable!(),
        };
        let mut destinations = std::collections::HashSet::new();
        for (made, dest, _) in &staged {
            let meta = made
                .symlink_metadata()
                .map_err(|_| "the converter wrote nothing")?;
            if !meta.is_file() || meta.len() == 0 {
                return Err("the converter wrote no regular output file".into());
            }
            if !destinations.insert(dest) {
                return Err("The selected files would have the same output name.".into());
            }
        }
        let count = staged.len();
        progress(
            tx,
            "convert",
            id,
            ask.request_id,
            CONVERSION_PROGRESS,
            PROGRESS_TOTAL,
            &ask.paths[0],
        );
        for (made, dest, from) in staged {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let landed = land(&made, &dest, &cancel)?;
            journalled.extend(step(&from, &landed));
            let done = CONVERSION_PROGRESS
                + (published.len() + 1) * (PROGRESS_TOTAL - CONVERSION_PROGRESS) / count;
            progress(
                tx,
                "convert",
                id,
                ask.request_id,
                done,
                PROGRESS_TOTAL,
                &landed,
            );
            published.push(landed);
        }
        Ok(())
    })();
    let line = finished(
        "convert",
        id,
        ask.request_id,
        &ask.paths
            .first()
            .map_or(String::new(), |p| p.exact_text().into_owned()),
        &published,
        outcome,
    );
    // What landed stays journalled when a later output fails or a cancel stops the rest.
    (line, journalled)
}

#[cfg(test)]
#[path = "convertbatch_tests.rs"]
mod tests;
