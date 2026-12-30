//! Composition tests for preview.nameBar (#523) with zoom bounds (B3) and expanded Quick Look (#517).
use super::super::preview_tests::{close, draw, file, press};
use super::super::quick_look_body_tests::mounted;
use super::super::test_shell::{land, row, set_cursor};
use crate::g2::quick_look_overlay::{Body, Hit};
use flea::jsondoc;
use gpui::{point, px, size, Entity, Modifiers, TestAppContext, VisualTestContext};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempFixture {
    dir: PathBuf,
    file: PathBuf,
}

impl TempFixture {
    fn new(name: &str, bytes: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "flea-ql-namebar-523-{}-{stamp}-{n}",
            std::process::id()
        ));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let file = dir.join(name);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .unwrap()
            .write_all(bytes)
            .unwrap();
        Self { dir, file }
    }
}

impl Drop for TempFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_dir(&self.dir);
    }
}

fn set_name_bar(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, on: bool) {
    let data = jsondoc::parse(&format!(
        r#"{{"preview":{{"nameBar":{}}}}}"#,
        if on { "true" } else { "false" }
    ))
    .unwrap();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.apply_settings(data.clone(), window, cx)
        });
    });
    draw(cx);
}

fn open_picture_body(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, body: Body) {
    set_cursor(shell, cx, 1);
    press(cx, "space");
    let view = shell.read_with(cx, |shell, _| {
        shell.quick_look.as_ref().expect("open card").view.clone()
    });
    view.update(cx, |ql, cx| {
        ql.set_svg_raster(Arc::new(|_, _| {
            Ok(Arc::new(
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

fn is_open(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .is_some_and(|ql| ql.view.read(cx).is_open())
    })
}

fn focused(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext) -> Option<Hit> {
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
fn name_bar_expanded_image_and_raw_avoid_duplicate_close_chip_and_keep_controls(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let rows = vec![row("alpha", true), file("portrait.png", "image-png")];
    land(&shell, &mut cx, "/files", rows, 2);
    set_name_bar(&shell, &mut cx, true);

    let fixture = TempFixture::new(
        "portrait.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"/>"#,
    );

    let cases = [
        (
            "image",
            Body::Image {
                path: fixture.file.clone(),
                w: 400.,
                h: 600.,
            },
            false,
        ),
        (
            "raw",
            Body::Raw {
                path: fixture.file.clone(),
                w: 400.,
                h: 600.,
                caption: "Embedded 400 x 600".into(),
            },
            true,
        ),
    ];

    for (label, body, is_raw) in cases {
        open_picture_body(&shell, &mut cx, body.clone());
        let floating_card = cx.debug_bounds("pv1-card").expect("floating card");
        assert!(floating_card.size.width < px(1200.));

        // Expand with e: card fills window, nameBar sits flush at y=0, and only bar's Close draws.
        press(&mut cx, "e");
        draw(&mut cx);
        let card = cx.debug_bounds("pv1-card").expect("expanded card");
        let bar = cx.debug_bounds("pv1-bar").expect("expanded name bar");
        let close_box = cx.debug_bounds("pv1-close").expect("bar close button");
        let picture = cx.debug_bounds("pv1-picture").expect("expanded picture");
        assert_eq!(card.size, size(px(1200.), px(760.)), "{label} fills window");
        assert_eq!(
            bar.origin.y,
            px(0.),
            "{label} expanded bar has no top border inset"
        );
        assert!(
            close_box.top() >= bar.top() && close_box.bottom() <= bar.bottom(),
            "{label} single close button lives inside nameBar, never a floating chip below it ({close_box:?} vs {bar:?})"
        );
        assert!(
            picture.top() >= bar.bottom(),
            "{label} expanded picture starts at or below nameBar"
        );

        // Clicking nameBar or picture (or RAW caption) stays open; empty ground closes.
        cx.simulate_click(
            point(bar.origin.x + px(48.), bar.center().y),
            Modifiers::none(),
        );
        draw(&mut cx);
        assert!(
            is_open(&shell, &mut cx),
            "{label} clicking nameBar keeps Quick Look open"
        );

        cx.simulate_click(picture.center(), Modifiers::none());
        draw(&mut cx);
        assert!(
            is_open(&shell, &mut cx),
            "{label} clicking picture keeps Quick Look open"
        );

        if is_raw {
            let caption = cx.debug_bounds("pv1-caption").expect("raw caption");
            cx.simulate_click(caption.center(), Modifiers::none());
            draw(&mut cx);
            assert!(
                is_open(&shell, &mut cx),
                "{label} clicking RAW caption keeps Quick Look open"
            );
        }

        assert!(
            picture.left() > px(40.),
            "{label} leaves empty ground on left"
        );
        cx.simulate_click(point(px(12.), px(380.)), Modifiers::none());
        draw(&mut cx);
        assert!(
            !is_open(&shell, &mut cx),
            "{label} clicking empty ground closes expanded card"
        );

        // Tab focuses nameBar Close, e toggles expand cleanly while keeping Close focus, Enter closes.
        open_picture_body(&shell, &mut cx, body);
        press(&mut cx, "e");
        draw(&mut cx);
        press(&mut cx, "tab");
        assert_eq!(
            focused(&shell, &mut cx),
            Some(Hit::Close),
            "{label} Tab focuses bar Close"
        );
        press(&mut cx, "e");
        draw(&mut cx);
        assert_eq!(
            focused(&shell, &mut cx),
            Some(Hit::Close),
            "{label} collapsing with nameBar keeps Close focus"
        );
        press(&mut cx, "e");
        draw(&mut cx);
        assert_eq!(focused(&shell, &mut cx), Some(Hit::Close));
        press(&mut cx, "enter");
        draw(&mut cx);
        assert!(
            !is_open(&shell, &mut cx),
            "{label} Tab then Enter closes expanded card"
        );
    }

    close(&shell, &mut cx);
}

#[gpui::test]
fn name_bar_off_preserves_expanded_close_chip_and_tab_enter_for_image_and_raw(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let rows = vec![row("alpha", true), file("photo.png", "image-png")];
    land(&shell, &mut cx, "/files", rows, 2);
    set_name_bar(&shell, &mut cx, false);

    let fixture = TempFixture::new(
        "photo.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"/>"#,
    );

    for (label, body) in [
        (
            "image",
            Body::Image {
                path: fixture.file.clone(),
                w: 400.,
                h: 600.,
            },
        ),
        (
            "raw",
            Body::Raw {
                path: fixture.file.clone(),
                w: 400.,
                h: 600.,
                caption: "Embedded 400 x 600".into(),
            },
        ),
    ] {
        open_picture_body(&shell, &mut cx, body);
        assert!(
            cx.debug_bounds("pv1-bar").is_none(),
            "{label} floating has no bar"
        );
        assert!(
            cx.debug_bounds("pv1-close").is_none(),
            "{label} floating has no close chip"
        );
        press(&mut cx, "tab");
        assert_eq!(
            focused(&shell, &mut cx),
            None,
            "{label} floating Tab leaves focus unset"
        );

        press(&mut cx, "e");
        draw(&mut cx);
        assert!(
            cx.debug_bounds("pv1-bar").is_none(),
            "{label} expanded still has no bar"
        );
        let chip = cx
            .debug_bounds("pv1-close")
            .expect("expanded barless picture renders floating close chip");
        assert!(chip.right() <= px(1200.) && chip.left() > px(1100.));
        assert!(chip.top() >= px(8.) && chip.bottom() < px(80.));

        press(&mut cx, "tab");
        assert_eq!(
            focused(&shell, &mut cx),
            Some(Hit::Close),
            "{label} Tab focuses floating close chip"
        );
        press(&mut cx, "e");
        assert_eq!(
            focused(&shell, &mut cx),
            None,
            "{label} collapsing barless picture clears close chip focus"
        );
        press(&mut cx, "e");
        press(&mut cx, "tab");
        press(&mut cx, "enter");
        draw(&mut cx);
        assert!(
            !is_open(&shell, &mut cx),
            "{label} Tab then Enter closes expanded barless picture"
        );
    }

    close(&shell, &mut cx);
}
