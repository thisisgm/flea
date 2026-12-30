//! The real asset path must retain its first pixels, then cover the physical rect after resizing.
use super::*;

mod session;
use gpui::{div, img, prelude::*, px, Render, TestAppContext, VisualTestContext};
use std::{path::Path, time::Duration};

struct Probe {
    refinement: Refinement,
    path: PathBuf,
    width: f64,
    height: f64,
    image: Arc<RenderImage>,
    active: bool,
    version: (u64, i64),
    first: Option<(i32, i32)>,
}
impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first.is_none() {
            let size = self.image.size(0);
            self.first = Some((size.width.0, size.height.0));
        }
        if self.active {
            let target = physical(self.width, self.height, window.scale_factor().into());
            if let Some(Ok(image)) =
                self.refinement
                    .poll(self.path.clone(), target, self.version, window, cx)
            {
                self.image = image;
            }
        }
        // Laid out as the column's fitted picture is, so the probe measures what production draws.
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                img(self.image.clone())
                    .w(px(self.width as f32))
                    .h(px(self.height as f32))
                    .object_fit(gpui::ObjectFit::Fill)
                    .debug_selector(|| "quality-probe".into()),
            )
    }
}
pub(crate) struct Root(pub(crate) PathBuf);
impl Root {
    pub(crate) fn new() -> Self {
        let output = std::process::Command::new("mktemp")
            .arg("-d")
            .arg(std::env::temp_dir().join("preview-refinement.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(output.status.success());
        let root = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        assert!(root.is_absolute());
        std::fs::write(root.join(".flea-test-sandbox"), "PREVIEW-QUALITY").unwrap();
        Self(root)
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        assert!(
            self.0.is_absolute()
                && self.0.starts_with(std::env::temp_dir())
                && self.0.join(".flea-test-sandbox").is_file()
        );
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}
fn wait(view: &gpui::Entity<Probe>, cx: &mut VisualTestContext, size: (u32, u32)) {
    let pixels = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let size = view.image.size(0);
            (size.width.0 as u32, size.height.0 as u32)
        })
    };
    for _ in 0..16 {
        draw(cx);
        if pixels(cx) == size {
            return;
        }
        cx.advance_clock(Duration::from_millis(1));
    }
    assert_eq!(
        pixels(cx),
        size,
        "the refinement must draw at its target size"
    );
}
fn svg(path: &Path) {
    std::fs::write(path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800"><path d="M0 0L1200 800M0 800L1200 0" stroke="black" stroke-width="0.7"/></svg>"#).unwrap();
}

#[gpui::test]
fn preview_quality_refines_without_a_blank_or_geometry_change(cx: &mut TestAppContext) {
    let root = Root::new();
    let path = root.0.join("fine.svg");
    svg(&path);
    let (view, mut cx) = cx.add_window_view(|_, _| Probe {
        refinement: Refinement::default(),
        path,
        width: 301.,
        height: 199.,
        image: Arc::new(RenderImage::from_bgra(8, 8, vec![255; 256]).unwrap()),
        active: true,
        version: (1, 1),
        first: None,
    });
    draw(&mut cx);
    assert_eq!(
        view.read_with(&cx, |v, _| v.first),
        Some((8, 8)),
        "the thumbnail paints before refinement"
    );
    for scale in [1., 1.25, 1.5, 2.] {
        cx.simulate_scale_factor_change(scale);
        draw(&mut cx);
        let before = cx.debug_bounds("quality-probe").unwrap();
        wait(&view, &mut cx, physical(301., 199., scale.into()));
        assert_eq!(
            cx.debug_bounds("quality-probe").unwrap(),
            before,
            "only pixels change"
        );
    }
    view.update(&mut cx, |v, cx| {
        v.active = false;
        v.refinement.clear(cx);
    });
}

#[gpui::test]
fn preview_quality_vectors_rasterize_again_for_size_and_cancel_old_work(cx: &mut TestAppContext) {
    let root = Root::new();
    let path = root.0.join("fine.svg");
    svg(&path);
    let (view, mut cx) = cx.add_window_view(|_, _| Probe {
        refinement: Refinement::default(),
        path,
        width: 101.,
        height: 67.,
        image: Arc::new(RenderImage::from_bgra(8, 8, vec![255; 256]).unwrap()),
        active: true,
        version: (1, 1),
        first: None,
    });
    cx.simulate_scale_factor_change(1.25);
    wait(&view, &mut cx, physical(101., 67., 1.25));
    let prior = view.read_with(&cx, |v, _| {
        v.refinement.requested.as_ref().unwrap().current.clone()
    });
    view.update(&mut cx, |v, _| {
        v.width = 211.;
        v.height = 139.;
    });
    wait(&view, &mut cx, physical(211., 139., 1.25));
    assert!(
        !prior.load(Ordering::Acquire),
        "resizing cancels the old request"
    );
    let current = view.read_with(&cx, |v, _| {
        v.refinement.requested.as_ref().unwrap().current.clone()
    });
    view.update(&mut cx, |v, cx| {
        v.active = false;
        v.refinement.clear(cx);
    });
    assert!(
        !current.load(Ordering::Acquire),
        "selection retirement cancels queued work"
    );
}

#[test]
fn preview_quality_refined_picture_keeps_the_basis_it_was_sized_from() {
    let picture = |w: u32, h: u32| {
        Arc::new(RenderImage::from_bgra(w, h, vec![0; (w * h * 4) as usize]).unwrap())
    };
    let (first, refined, other) = (picture(256, 171), picture(187, 124), picture(300, 200));
    let mut basis = Basis::default();
    assert_eq!(basis.of(&first), (256, 171));
    basis.made(&refined, (256, 171));
    assert_eq!(
        basis.of(&refined),
        (256, 171),
        "a refined picture never resizes its own request"
    );
    assert_eq!(
        basis.of(&other),
        (300, 200),
        "any other picture is its own basis"
    );
}

#[gpui::test]
fn preview_quality_a_dropped_refinement_releases_its_picture(cx: &mut TestAppContext) {
    let root = Root::new();
    let path = root.0.join("fine.svg");
    svg(&path);
    let (view, mut cx) = cx.add_window_view(|_, _| Probe {
        refinement: Refinement::default(),
        path,
        width: 101.,
        height: 67.,
        image: Arc::new(RenderImage::from_bgra(8, 8, vec![255; 256]).unwrap()),
        active: true,
        version: (1, 1),
        first: None,
    });
    cx.simulate_scale_factor_change(1.25);
    wait(&view, &mut cx, physical(101., 67., 1.25));
    let ready = view.read_with(&cx, |v, _| {
        Rc::downgrade(v.refinement.result.as_ref().unwrap())
    });
    view.update(&mut cx, |v, _| {
        v.refinement = Refinement::default();
        v.width = 103.;
    });
    wait(&view, &mut cx, physical(103., 67., 1.25));
    assert!(
        ready.upgrade().is_none(),
        "the dropped request released its result slot"
    );
    view.update(&mut cx, |v, cx| {
        v.active = false;
        v.refinement.clear(cx);
    });
}

#[gpui::test]
fn preview_quality_validates_a_direct_recall_after_a_same_version_replacement(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::MetadataExt;
    let root = Root::new();
    let path = root.0.join("source.svg");
    let replacement = root.0.join("replacement.svg");
    let source = |color: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="41" height="27"><rect width="41" height="27" fill="{color}"/></svg>"#
        )
    };
    std::fs::write(&path, source("red")).unwrap();
    let before = path.metadata().unwrap();
    let version = (before.len(), before.mtime());
    let identity = reuse::file_identity(&path);
    let stale = Arc::new(RenderImage::from_bgra(41, 27, vec![255; 41 * 27 * 4]).unwrap());
    let guard = reuse::KEEP_GATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    assert!(reuse::keep_locked(
        &path,
        version,
        (41, 27),
        &stale,
        identity
    ));
    std::fs::write(&replacement, source("tan")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&replacement)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(before.modified().unwrap()))
        .unwrap();
    std::fs::rename(replacement, &path).unwrap();
    let after = path.metadata().unwrap();
    assert_eq!(
        (after.len(), after.modified().unwrap()),
        (before.len(), before.modified().unwrap())
    );
    assert_ne!(after.ino(), before.ino());
    let (_, still_kept) = reuse::kept(&path, version).unwrap();
    assert!(Arc::ptr_eq(&still_kept, &stale));
    let current = reuse::file_identity(&path).unwrap();
    assert!(reuse::recall(&path, version, (41, 27), current).is_none());
    drop(guard);
    let seed = Arc::new(RenderImage::from_bgra(1, 1, vec![0; 4]).unwrap());
    let (view, mut cx) = cx.add_window_view(|_, _| Probe {
        refinement: Refinement::default(),
        path,
        width: 41.,
        height: 27.,
        image: seed,
        active: true,
        version,
        first: None,
    });
    cx.simulate_scale_factor_change(1.);
    wait(&view, &mut cx, (41, 27));
    view.read_with(&cx, |view, _| {
        assert!(view.refinement.ready);
        assert!(!Arc::ptr_eq(&view.image, &stale));
        assert_ne!(view.image.as_bytes(0), stale.as_bytes(0));
    });
}

#[test]
fn preview_quality_recalls_a_sharp_picture_while_both_decode_permits_are_held() {
    let root = Root::new();
    let path = root.0.join("source.svg");
    svg(&path);
    let size = (1, 1);
    let version = (1, 1);
    let sharp = Arc::new(RenderImage::from_bgra(1, 1, vec![255; 4]).unwrap());
    let _guard = reuse::KEEP_GATE
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    assert!(reuse::keep_locked(
        &path,
        version,
        size,
        &sharp,
        reuse::file_identity(&path)
    ));

    let (send, receive) = async_channel::bounded(2);
    for _ in 0..2 {
        send.try_send(()).unwrap();
    }
    let held = [(); 2].map(|()| {
        receive.try_recv().unwrap();
        Permit(send.clone())
    });
    let request = Request {
        path,
        size,
        version,
        retention: Retention::Shared,
        current: Arc::new(AtomicBool::new(true)),
        seed: Arc::new(Mutex::new(None)),
        after_render: None,
    };
    let result = futures_lite::future::block_on(futures_lite::future::poll_once(decode(
        request,
        (send, receive),
    )));
    let recalled = result.expect("cache hit waits for no permit").unwrap();
    assert!(Arc::ptr_eq(&recalled.image, &sharp));
    drop(held);
}

#[test]
fn preview_quality_recalls_a_sharp_picture_kept_while_waiting_for_a_permit() {
    let root = Root::new();
    let path = root.0.join("queued.svg");
    svg(&path);
    let size = (1, 1);
    let version = (1, 1);
    let sharp = Arc::new(RenderImage::from_bgra(1, 1, vec![255; 4]).unwrap());
    let (send, receive) = async_channel::bounded(1);
    let request = Request {
        path: path.clone(),
        size,
        version,
        retention: Retention::Shared,
        current: Arc::new(AtomicBool::new(true)),
        seed: Arc::new(Mutex::new(None)),
        after_render: None,
    };
    let mut queued = std::pin::pin!(decode(request, (send.clone(), receive)));
    assert!(
        futures_lite::future::block_on(futures_lite::future::poll_once(queued.as_mut())).is_none()
    );
    assert!(reuse::keep(
        &path,
        version,
        size,
        &sharp,
        reuse::file_identity(&path)
    ));
    send.try_send(()).unwrap();

    let recalled = futures_lite::future::block_on(queued).unwrap();
    assert!(Arc::ptr_eq(&recalled.image, &sharp));
    assert_eq!(reuse::decodes(&path), 0);
}
