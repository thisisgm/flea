// CPU thumbnail worker ported from PR #402 by @k-kostin.
use super::{discard, publish, record_failure_for, Job, Outcome, Tables, THUMB_SIZE};
use crate::backend::{
    child, imgthumb, model3d, model3dcache, regfile, sandbox, thumbbind, thumbcache, thumbwrite,
};
use flea::bytename::{view, ExactText as _};
use flea::ui_logic_model_preview::{color::Palette, render_thumbnail};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

pub(crate) const MIME: &str = "model/x-flea-3d";
const TIMEOUT: Duration = Duration::from_secs(2);
const ADDRESS_SPACE: u64 = 256 * 1024 * 1024;
const MAX_SIZE: usize = 512;
const PALETTE: Palette = Palette {
    foreground: [0.65, 0.68, 0.73],
    ground: [0.1, 0.1, 0.12],
    muted: [0.4, 0.4, 0.45],
    frame: [0.5, 0.5, 0.52],
};

pub(in crate::backend) fn format(name: &str) -> Option<&'static str> {
    let extension = name.rsplit_once('.')?.1;
    (!extension.eq_ignore_ascii_case("g")).then(|| model3d::supported(name))?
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
    let Ok(input) = job.path.canonicalize() else {
        return Outcome::Failed;
    };
    let Ok(before) = input.metadata() else {
        return Outcome::Failed;
    };
    let Ok(exe) = std::env::current_exe() else {
        return Outcome::Failed;
    };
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
    ];
    let Some(full) = thumbbind::wrap_with(&inner, &input, &temp, |inner, input, output| {
        sandbox::wrap_with(inner, input, output, Some(2), ADDRESS_SPACE)
    }) else {
        return discard(&temp);
    };
    if let Some(trace) = job.trace.as_mut() {
        trace.spawned = trace.at.elapsed();
    }
    let verdict = child::run_with_timeout(&full, TIMEOUT);
    if let Some(trace) = job.trace.as_mut() {
        trace.exited = trace.at.elapsed();
    }
    if !job
        .path
        .metadata()
        .is_ok_and(|after| model3dcache::same(&before, &after))
    {
        return discard(&temp);
    }
    if matches!(verdict, child::Ran::Succeeded) && super::wrote_something(&temp) {
        return publish(&temp, &key, job.mtime, dest);
    }
    if super::records_marker(&verdict, super::super::extclass::classify(&job.path)) {
        record_failure_for(
            &tables.cache,
            &key,
            job.mtime,
            tables.specs.fingerprint(),
            job.trash_identity.as_deref(),
        );
    }
    discard(&temp)
}

pub(crate) fn worker(args: &[String]) -> i32 {
    let [format, input, output, size] = args else {
        return 2;
    };
    let Ok(size) = size.parse::<usize>() else {
        return 2;
    };
    if !(1..=MAX_SIZE).contains(&size) {
        return 2;
    }
    let outcome = (|| {
        let (source, metadata) =
            regfile::open_if_regular_with_meta(&view(input), crate::oflags::O_NOFOLLOW).ok()?;
        if metadata.len() > model3d::THUMB_INPUT as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        source
            .take(model3d::THUMB_INPUT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        let png = render(format, &bytes, size)?;
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .custom_flags(crate::oflags::O_NOFOLLOW)
            .open(view(output))
            .ok()?
            .write_all(&png)
            .ok()
    })();
    i32::from(outcome.is_none())
}

fn render(format: &str, bytes: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut model = model3d::parse_thumbnail(format, bytes, true).ok()?;
    if !model.thumbnails.is_empty() {
        if let Some(png) = embedded(&model.thumbnails, size as u32) {
            return Some(png);
        }
        drop(model);
        model = model3d::parse_thumbnail(format, bytes, false).ok()?;
    }
    let scene = flea::preview_model::scene_from_model(&model).ok()?;
    drop(model);
    let plate = if scene.is_toolpath() {
        0
    } else {
        (0..scene.plate_count()).find(|&plate| !scene.plate_triangles(plate).is_empty())?
    };
    let rgba = render_thumbnail(&scene, plate, size, size, PALETTE)?;
    if !rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0) {
        return None;
    }
    imgthumb::pngio::PngLib::load(imgthumb::pngio::SONAME)?.encode(
        &rgba,
        size as u32,
        size as u32,
        4,
    )
}

fn embedded(thumbnails: &[model3d::Thumbnail], size: u32) -> Option<Vec<u8>> {
    use imgthumb::ImageFormat;
    let codecs = imgthumb::Codecs::load()?;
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
            if let Some(png) = imgthumb::process_bytes(&codecs, &thumbnail.bytes, size, kind) {
                return Some(png);
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "thumbs_model_tests.rs"]
mod tests;
