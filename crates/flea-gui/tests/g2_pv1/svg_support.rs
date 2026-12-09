//! Shared fixtures and raster assertions for the Quick Look picture tests.
use super::scenes::ql_svg;
use super::{Body, Subject};
use flea::ui_logic_preview_core::pixels::MAX_SVG_BYTES;
use flea_gui::g2::quick_look_overlay::QuickLook;
use gpui::{Entity, ImgResourceLoader, RenderImage, Resource, VisualTestContext};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) fn mkfifo(path: &Path) {
    assert!(
        std::process::Command::new("mkfifo")
            .arg("--")
            .arg(path)
            .status()
            .unwrap()
            .success(),
        "mkfifo makes the fixture"
    );
}

pub(super) fn raster_of(
    cx: &VisualTestContext,
    look: &Entity<QuickLook>,
) -> Option<Arc<RenderImage>> {
    look.read_with(cx, |look, _| look.svg_raster())
}

pub(super) fn in_atlas(cx: &mut VisualTestContext, image: &Arc<RenderImage>) -> bool {
    cx.update(|window, _| window.has_image_atlas_entry(image))
}

/// How many of the tracked rasters hold a sprite-atlas tile right now.
pub(super) fn held(cx: &mut VisualTestContext, seen: &[Arc<RenderImage>]) -> usize {
    seen.iter()
        .filter(|image| cx.update(|window, _| window.has_image_atlas_entry(image)))
        .count()
}

/// Whether GPUI's asset cache holds the file: the probe that catches a vector handed to img(path).
pub(super) fn gpui_loaded(cx: &mut VisualTestContext, path: &Path) -> bool {
    let res = Resource::Path(Arc::from(path));
    cx.update(|_, cx| cx.has_asset::<ImgResourceLoader>(&res))
}

/// Waits for a raster whose id is not `not`, draining the executors between polls.
pub(super) fn wait_for_raster(
    cx: &mut VisualTestContext,
    look: &Entity<QuickLook>,
    not: Option<usize>,
) -> Arc<RenderImage> {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if let Some(image) = raster_of(cx, look) {
            if not != Some(image.id.0) {
                return image;
            }
        }
        assert!(start.elapsed() < Duration::from_secs(30), "a raster lands");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits for a drawn element, draining the executors between polls.
pub(super) fn wait_for_selector(cx: &mut VisualTestContext, selector: &'static str) {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if cx.debug_bounds(selector).is_some() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "{selector} draws"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The unit's marked scratch parent; tests run on West too, so it is created when missing.
fn scratch() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.superpowers/g2-pv1/fix8")
}

/// A root of this run's own with its marker: every fixture and delete stays inside it.
pub(super) fn sandbox(tag: &str) -> PathBuf {
    let parent = scratch();
    std::fs::create_dir_all(&parent).expect("the unit's fix8 root");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock")
        .as_nanos();
    let root = parent.join(format!("test-{tag}-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&root).expect("a sandbox root");
    std::fs::write(root.join(".flea-test-sandbox"), "g2-pv1 svg test\n").expect("a marker");
    root
}

/// Removes only this run's marked root: absolute, non-empty, under the unit parent, marker present.
pub(super) fn free_sandbox(root: &Path) {
    let parent = scratch().canonicalize().expect("the unit's fix8 root");
    let ours = root.is_absolute()
        && root.file_name().is_some()
        && root.join(".flea-test-sandbox").is_file()
        && root.parent().and_then(|path| path.canonicalize().ok()) == Some(parent);
    if ours {
        std::fs::remove_dir_all(root).expect("the sandbox root removes");
    }
}

pub(super) fn at(path: &Path) -> Subject {
    let mut subject = ql_svg();
    if let Body::Image { path: slot, .. } = &mut subject.body {
        *slot = path.to_path_buf();
    }
    subject
}

pub(super) fn oversize_svg() -> String {
    // A valid document padded past the byte bound inside a comment, so the parse itself is cheap.
    let head = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"800\" height=\"600\"><rect width=\"800\" height=\"600\" fill=\"#3366cc\"/><!--";
    let tail = "--></svg>";
    let pad = MAX_SVG_BYTES as usize + 1024 - head.len() - tail.len();
    let mut text = String::with_capacity(MAX_SVG_BYTES as usize + 1024);
    text.push_str(head);
    text.extend(std::iter::repeat_n('x', pad));
    text.push_str(tail);
    text
}
