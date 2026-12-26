// CPU thumbnail worker ported from PR #402 by @k-kostin.
use super::{discard, publish_if, record_failure_if, source, Job, Outcome, Tables, THUMB_SIZE};
use crate::backend::{
    child, imgthumb, model3d, model3dcache, regfile, sandbox, thumbbind, thumbcache, thumbwrite,
};
use flea::bytename::{view, ExactText as _};
use flea::ui_logic_model_preview::{color::Palette, render_thumbnail};
use imgthumb::{DecodeError, ImageFormat};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

pub(crate) const MIME: &str = "model/x-flea-3d";
const TIMEOUT: Duration = Duration::from_secs(2);
const ADDRESS_SPACE: u64 = 256 * 1024 * 1024;
const MAX_SIZE: usize = 512;
// bwrap and prlimit use ordinary failure statuses, so only this worker may confirm a refusal.
const REFUSED: i32 = 42;
const MACHINE: i32 = 2;
const PALETTE: Palette = Palette {
    foreground: [0.65, 0.68, 0.73],
    ground: [0.1, 0.1, 0.12],
    muted: [0.4, 0.4, 0.45],
    frame: [0.5, 0.5, 0.52],
};

pub(in crate::backend) fn format(name: &str) -> Option<&'static str> {
    let name = flea::bytename::display(name);
    let extension = name.rsplit_once('.')?.1;
    (!extension.eq_ignore_ascii_case("g")).then(|| model3d::supported(&name))?
}

pub(in crate::backend) fn provider_mimes(format: &str) -> &'static [&'static str] {
    match format {
        "stl" => &[
            "model/stl",
            "application/sla",
            "application/vnd.ms-pki.stl",
            "model/x.stl-ascii",
            "model/x.stl-binary",
        ],
        "3mf" => &[
            "model/3mf",
            "application/vnd.ms-package.3dmanufacturing-3dmodel+xml",
        ],
        "obj" => &["model/obj", "application/x-tgif"],
        "off" => &["model/x-geomview-off", "application/x-off"],
        "ply" => &["model/ply", "application/x-ply"],
        "glb" => &["model/gltf-binary"],
        "gltf" => &["model/gltf+json"],
        "amf" => &["model/amf", "application/x-amf"],
        "gcode" => &["text/x.gcode", "text/x-gcode", "application/x-gcode"],
        "bgcode" => &["application/x-bgcode"],
        _ => &[],
    }
}

pub(super) fn run(tables: &Tables, job: &mut Job) -> Outcome {
    let Ok(exe) = std::env::current_exe() else {
        return Outcome::Failed;
    };
    run_with(tables, job, &exe, |full| {
        child::run_with_refusal_code(full, TIMEOUT, REFUSED)
    })
}

fn run_with(
    tables: &Tables,
    job: &mut Job,
    exe: &Path,
    decode: impl FnOnce(&[String]) -> child::Ran,
) -> Outcome {
    let Some(kind) = job
        .path
        .file_name()
        .and_then(|name| format(&name.exact_text()))
    else {
        return Outcome::Failed;
    };
    let key = thumbcache::uri_for(&job.path);
    let dest = tables
        .cache
        .large_path_for(&key, job.trash_identity.as_deref());
    let Some(dir) = dest.parent() else {
        return Outcome::Failed;
    };
    if !crate::cachewrite::allowed(&dest)
        || !sandbox::available()
        || std::fs::create_dir_all(dir).is_err()
    {
        return Outcome::Failed;
    }
    let Some(source) = source::Source::capture(&job.path, job.mtime) else {
        return Outcome::Failed;
    };
    let input = &source.abs;
    let Some(temp) = thumbwrite::exclusive_temp(dir) else {
        return Outcome::Failed;
    };
    let inner = [
        exe.exact_text().into_owned(),
        "--3d-thumbnail-worker".into(),
        kind.into(),
        input.exact_text().into_owned(),
        temp.exact_text().into_owned(),
        THUMB_SIZE.to_string(),
        source.version(),
    ];
    let Some(full) = thumbbind::wrap_with(&inner, input, &temp, |inner, input, output| {
        sandbox::limit_files(sandbox::wrap_with(inner, input, output, Some(2), ADDRESS_SPACE), sandbox::THUMB_FILE_BYTES)
    }) else {
        return discard(&temp);
    };
    if let Some(trace) = job.trace.as_mut() {
        trace.spawned = trace.at.elapsed();
    }
    let verdict = decode(&full);
    if let Some(trace) = job.trace.as_mut() {
        trace.exited = trace.at.elapsed();
    }
    if matches!(verdict, child::Ran::Succeeded) && super::wrote_something(&temp) {
        return publish_if(&temp, &key, job.mtime, dest, || source.current());
    }
    if !matches!(verdict, child::Ran::Succeeded)
        && super::records_marker(&verdict, super::super::extclass::classify(&job.path))
    {
        record_failure_if(
            &tables.cache,
            &key,
            job.mtime,
            tables.specs.fingerprint(),
            job.trash_identity.as_deref(),
            || source.current(),
        );
    }
    discard(&temp)
}

pub(crate) fn worker(args: &[String]) -> i32 {
    // A file that is too large ends this process by abort, which is no crash to keep a core of.
    flea::forkjail::forbid_dumping();
    worker_result(args, render).err().unwrap_or(0)
}

fn worker_result(
    args: &[String],
    render: impl FnOnce(&str, &[u8], usize) -> Result<Vec<u8>, i32>,
) -> Result<(), i32> {
    let [format, input, output, size, version] = args else {
        return Err(MACHINE);
    };
    let size = size
        .parse::<usize>()
        .ok()
        .filter(|size| (1..=MAX_SIZE).contains(size))
        .ok_or(MACHINE)?;
    let (source, metadata) =
        regfile::open_if_regular_with_meta(&view(input), crate::oflags::O_NOFOLLOW)
            .map_err(|_| MACHINE)?;
    if source::version(&metadata) != *version {
        return Err(MACHINE);
    }
    if metadata.len() > model3d::THUMB_INPUT as u64 {
        return Err(REFUSED);
    }
    let mut bytes = Vec::new();
    source
        .take(model3d::THUMB_INPUT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| MACHINE)?;
    let png = render(format, &bytes, size)?;
    std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .custom_flags(crate::oflags::O_NOFOLLOW)
        .open(view(output))
        .and_then(|mut output| output.write_all(&png))
        .map_err(|_| MACHINE)
}

fn render(format: &str, bytes: &[u8], size: usize) -> Result<Vec<u8>, i32> {
    render_with(format, bytes, size, |thumbnails| {
        let codecs = imgthumb::Codecs::load_raster().ok_or(DecodeError::Machine)?;
        embedded(thumbnails, |bytes, kind| {
            imgthumb::process_embedded(&codecs, bytes, size as u32, kind)
        })
    })
}

fn render_with(
    format: &str,
    bytes: &[u8],
    size: usize,
    decode_embedded: impl FnOnce(&[model3d::Thumbnail]) -> Result<Vec<u8>, DecodeError>,
) -> Result<Vec<u8>, i32> {
    let mut model = model3d::parse_thumbnail(format, bytes, true).map_err(|_| REFUSED)?;
    let mut unrenderable = REFUSED;
    if !model.thumbnails.is_empty() {
        match decode_embedded(&model.thumbnails) {
            Ok(png) => return Ok(png),
            Err(DecodeError::Machine) => unrenderable = MACHINE,
            Err(DecodeError::Refused) => {}
        }
        drop(model);
        model = model3d::parse_thumbnail(format, bytes, false).map_err(|_| unrenderable)?;
    }
    let scene = flea::preview_model::scene_from_model(&model).map_err(|_| unrenderable)?;
    drop(model);
    let plate = if scene.is_toolpath() {
        0
    } else {
        (0..scene.plate_count())
            .find(|&plate| !scene.plate_triangles(plate).is_empty())
            .ok_or(unrenderable)?
    };
    let rgba = render_thumbnail(&scene, plate, size, size, PALETTE).ok_or(unrenderable)?;
    if !rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0) {
        return Err(unrenderable);
    }
    imgthumb::pngio::PngLib::load(imgthumb::pngio::SONAME)
        .ok_or(MACHINE)?
        .encode(&rgba, size as u32, size as u32, 4)
        .ok_or(MACHINE)
}

fn embedded(
    thumbnails: &[model3d::Thumbnail],
    mut decode: impl FnMut(&[u8], ImageFormat) -> Result<Vec<u8>, DecodeError>,
) -> Result<Vec<u8>, DecodeError> {
    let mut failure = DecodeError::Refused;
    let rank = |thumbnail: &model3d::Thumbnail| match thumbnail.plate {
        None => 0,
        Some(0) => 1,
        Some(_) => 2,
    };
    for priority in 0..=2 {
        for thumbnail in thumbnails.iter().filter(|t| rank(t) == priority) {
            let kind = match thumbnail.format.as_str() {
                "png" if model3dcache::png(&thumbnail.bytes) => ImageFormat::Png,
                "jpg" => ImageFormat::Jpeg,
                "qoi" => ImageFormat::Qoi,
                _ => continue,
            };
            match decode(&thumbnail.bytes, kind) {
                Ok(png) => return Ok(png),
                Err(DecodeError::Machine) => failure = DecodeError::Machine,
                Err(DecodeError::Refused) => {}
            }
        }
    }
    Err(failure)
}

#[cfg(test)]
#[path = "thumbs_model_tests.rs"]
mod tests;
