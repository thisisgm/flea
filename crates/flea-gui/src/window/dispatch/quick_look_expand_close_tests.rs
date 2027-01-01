//! Expanded image and RAW close-chip pointer, empty-ground, and keyboard focus tests.
use super::{
    super::super::{
        preview_tests::{close, draw, file, press},
        quick_look_body_tests::mounted,
        test_shell::{land, row},
    },
    open_row,
};
use crate::g2::quick_look_overlay::{Body, Hit};
use gpui::{px, size, TestAppContext};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempSvg {
    dir: PathBuf,
    file: PathBuf,
}

impl TempSvg {
    fn new(svg: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "flea-ql-expand-517-{}-{stamp}-{n}",
            std::process::id()
        ));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let file = dir.join("sample.svg");
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .unwrap()
            .write_all(svg)
            .unwrap();
        Self { dir, file }
    }
}

impl Drop for TempSvg {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_dir(&self.dir);
    }
}

fn open_revealed_body(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    body: Body,
) {
    open_row(shell, cx, 1);
    let view = shell.read_with(cx, |shell, _| {
        shell.quick_look.as_ref().expect("open card").view.clone()
    });
    view.update(cx, |ql, cx| {
        ql.set_svg_raster(std::sync::Arc::new(|_, _| {
            Ok(std::sync::Arc::new(
                gpui::RenderImage::from_bgra(2, 2, vec![255; 16]).unwrap(),
            ))
        }));
        if let Some(subject) = ql.subject.as_mut() {
            subject.body = body;
        }
        ql.reveal(cx);
    });
    draw(cx);
    cx.run_until_parked();
    draw(cx);
}

fn open_revealed_image(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    path: &Path,
    w: f64,
    h: f64,
) {
    open_revealed_body(
        shell,
        cx,
        Body::Image {
            path: path.to_path_buf(),
            w,
            h,
        },
    );
}

fn quick_look_open(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
) -> bool {
    shell.read_with(cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .is_some_and(|ql| ql.view.read(cx).is_open())
    })
}

fn quick_look_focused(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
) -> Option<Hit> {
    shell.read_with(cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .expect("open card")
            .view
            .read(cx)
            .focused()
    })
}

#[gpui::test]
fn expanded_image_close_button_and_empty_ground_close_quick_look(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let rows = vec![row("alpha", true), file("photo.png", "image-png")];
    land(&shell, &mut cx, "/files", rows, 2);

    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);

    // Floating image has no top-right close button, expands on e, and closes on close button click.
    open_revealed_image(&shell, &mut cx, &svg_file.file, 1200., 760.);
    assert!(cx.debug_bounds("pv1-close").is_none());
    press(&mut cx, "e");
    draw(&mut cx);
    let close_box = cx
        .debug_bounds("pv1-close")
        .expect("expanded image renders top-right close button");
    assert!(close_box.right() <= px(1200.) && close_box.left() > px(1100.));
    assert!(close_box.top() >= px(0.) && close_box.bottom() < px(80.));
    cx.simulate_click(close_box.center(), gpui::Modifiers::none());
    draw(&mut cx);
    assert!(
        !quick_look_open(&shell, &mut cx),
        "close button closes expanded image"
    );

    // Toggling back to floating removes the close button and keeps Escape working.
    open_revealed_image(&shell, &mut cx, &svg_file.file, 600., 400.);
    press(&mut cx, "e");
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-close").is_some());
    press(&mut cx, "e");
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-close").is_none());
    press(&mut cx, "escape");
    assert!(
        !quick_look_open(&shell, &mut cx),
        "Escape still closes floating image"
    );

    // Non-full-bleed expanded image: clicking the image stays open; clicking empty ground closes.
    open_revealed_image(&shell, &mut cx, &svg_file.file, 400., 600.);
    press(&mut cx, "e");
    draw(&mut cx);
    let picture = cx.debug_bounds("pv1-picture").expect("picture bounds");
    assert!(
        picture.left() > px(40.),
        "centered image leaves empty ground on left"
    );
    cx.simulate_click(picture.center(), gpui::Modifiers::none());
    draw(&mut cx);
    assert!(
        quick_look_open(&shell, &mut cx),
        "clicking the image keeps Quick Look open"
    );
    cx.simulate_click(gpui::point(px(12.), px(380.)), gpui::Modifiers::none());
    draw(&mut cx);
    assert!(
        !quick_look_open(&shell, &mut cx),
        "clicking empty ground closes expanded image"
    );

    close(&shell, &mut cx);
}

#[gpui::test]
fn expanded_image_close_button_focuses_on_tab_and_closes_on_enter(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let rows = vec![row("alpha", true), file("photo.png", "image-png")];
    land(&shell, &mut cx, "/files", rows, 2);

    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);

    // Floating image has no close chip so Tab leaves focus unset and Enter does not close.
    open_revealed_image(&shell, &mut cx, &svg_file.file, 1200., 760.);
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), None);
    press(&mut cx, "enter");
    assert!(quick_look_open(&shell, &mut cx));

    // Expanded image focuses Hit::Close on Tab while staying anchored top-right, toggles off on second Tab, and clears on collapse.
    press(&mut cx, "e");
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
    let chip = cx
        .debug_bounds("pv1-close")
        .expect("focused close chip stays rendered");
    assert!(chip.right() <= px(1200.) && chip.left() > px(1100.));
    assert!(chip.top() >= px(0.) && chip.bottom() < px(80.));
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), None);
    press(&mut cx, "shift-tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
    press(&mut cx, "e");
    assert_eq!(
        quick_look_focused(&shell, &mut cx),
        None,
        "collapsing back to floating clears close focus"
    );
    press(&mut cx, "enter");
    assert!(quick_look_open(&shell, &mut cx));

    // Expanded image: Tab then Enter closes Quick Look.
    press(&mut cx, "e");
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
    press(&mut cx, "enter");
    assert!(
        !quick_look_open(&shell, &mut cx),
        "Tab then Enter closes expanded image"
    );

    // Expanded image: Tab then Space closes Quick Look.
    open_revealed_image(&shell, &mut cx, &svg_file.file, 1200., 760.);
    press(&mut cx, "e");
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
    press(&mut cx, "space");
    assert!(
        !quick_look_open(&shell, &mut cx),
        "Tab then Space closes expanded image"
    );

    // Expanded RAW image also includes the close chip in the keyboard focus walk.
    open_revealed_body(
        &shell,
        &mut cx,
        Body::Raw {
            path: svg_file.file.clone(),
            w: 1200.,
            h: 760.,
            caption: "Embedded 1200 x 760".into(),
        },
    );
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), None);
    press(&mut cx, "e");
    press(&mut cx, "tab");
    assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
    press(&mut cx, "enter");
    assert!(
        !quick_look_open(&shell, &mut cx),
        "Tab then Enter closes expanded RAW preview"
    );

    close(&shell, &mut cx);
}

fn chip_quads(window: &gpui::Window, bounds: gpui::Bounds<gpui::Pixels>) -> Vec<gpui::Quad> {
    let scale = window.scale_factor();
    let chip = bounds.scale(scale);
    window
        .painted_quads()
        .into_iter()
        .filter(|q| {
            (q.bounds.origin.x.0 - chip.origin.x.0).abs() < scale
                && (q.bounds.origin.y.0 - chip.origin.y.0).abs() < scale
                && (q.bounds.size.width.0 - chip.size.width.0).abs() < scale
                && (q.bounds.size.height.0 - chip.size.height.0).abs() < scale
        })
        .collect()
}

#[gpui::test]
fn expanded_image_close_chip_focus_uses_borderless_tonal_fill(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let rows = vec![row("alpha", true), file("photo.png", "image-png")];
    land(&shell, &mut cx, "/files", rows, 2);

    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    open_revealed_image(&shell, &mut cx, &svg_file.file, 1200., 760.);
    press(&mut cx, "e");
    draw(&mut cx);
    let rest_bounds = cx.debug_bounds("pv1-close").expect("rest close chip");

    press(&mut cx, "tab");
    draw(&mut cx);
    assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
    let focus_bounds = cx.debug_bounds("pv1-close").expect("focused close chip");
    assert_eq!(rest_bounds, focus_bounds, "0 px shift");

    let colors = cx.update(|_, cx| {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        crate::controls::Colors::for_theme(theme, theme.surface, theme.foreground)
    });
    cx.update(|window, _| {
        let quads = chip_quads(window, focus_bounds);
        assert!(
            quads
                .iter()
                .any(|q| q.background.as_solid() == Some(colors.secondary_focus[0])),
            "focused close chip must use tonal secondary_focus fill: {quads:?}"
        );
        assert!(
            quads
                .iter()
                .all(|q| q.border_widths == gpui::Edges::all(gpui::ScaledPixels(0.))),
            "focused close chip must paint zero border (R1): {quads:?}"
        );
    });

    close(&shell, &mut cx);
}

#[path = "quick_look_expand_close_ink_tests.rs"]
mod ink_tests;

#[path = "quick_look_expand_close_rearm_tests.rs"]
mod rearm_tests;
