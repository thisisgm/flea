use super::{
    super::{answer, file, meta},
    draw, land, open, sent,
};
use crate::{
    g2::{
        doc_preview::{render::Reply, surface::Surface},
        model_preview::{live::Model, Phase},
    },
    state::Shell,
    window::selection_preview::{Frame, Mounted},
};
use flea::ui_logic_model_preview::{color::Palette, scene::Scene};
use gpui::{
    point, px, Entity, Modifiers, MouseButton, RenderImage, TestAppContext, VisualTestContext,
};
use std::{sync::Arc, time::Duration};

fn load(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str, icon: &str, kind: &str) {
    land(
        shell,
        cx,
        "/files",
        vec![file(name, icon, kind, 0o100644)],
        1,
    );
    answer(
        shell,
        cx,
        r#"{"t":"fsinfo","path":"/files","fs":"tmpfs","dev":1,"total":100,"free":90,"class":"local"}"#,
    );
    draw(cx);
    meta(shell, cx, &sent(), "");
}

fn mount<T>(
    shell: &Entity<Shell>,
    cx: &VisualTestContext,
    child: impl FnOnce(&Mounted) -> Option<Entity<T>>,
) -> Entity<T>
where
    T: 'static,
{
    shell.read_with(cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap();
        let preview = preview.read(cx);
        let frame: &Frame = preview.pending.as_ref().or(preview.drawn.as_ref()).unwrap();
        child(&frame.mounted).unwrap()
    })
}

fn drag_without_raster_work(
    cx: &mut VisualTestContext,
    cancel: bool,
    count: impl Fn(&VisualTestContext) -> usize,
) {
    let divider = cx.debug_bounds("list-preview-divider").unwrap();
    let start = divider.center();
    let before = count(cx);
    let mut end = start;
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for distance in [32., 63., 94.] {
        end = point(start.x + px(distance), start.y);
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        draw(cx);
        assert_ne!(cx.debug_bounds("list-preview-divider"), Some(divider));
        assert_eq!(count(cx), before, "raster work during drag at {distance}px");
    }
    if cancel {
        cx.simulate_keystrokes("escape");
    }
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw(cx);
    if cancel {
        assert_eq!(cx.debug_bounds("list-preview-divider"), Some(divider));
        assert_eq!(count(cx), before);
    }
}

#[gpui::test]
fn list_preview_divider_defers_pdf_page_requests_until_release(cx: &mut TestAppContext) {
    const DOC: u64 = 91;
    const PAGES: usize = 3;
    let (shell, cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    load(&shell, cx, "pages.pdf", "application-pdf", "PDF document");
    let pdf = mount(&shell, cx, |child| match child {
        Mounted::Pdf(pdf) => Some(pdf.clone()),
        _ => None,
    });
    let render_pages = |surface: &mut Surface| {
        for page in 0..PAGES {
            surface.reply(
                Reply::Rendered {
                    doc: DOC,
                    page,
                    width: surface.render_width,
                    image: Arc::new(RenderImage::from_bgra(1, 1, vec![255; 4]).unwrap()),
                    took: Duration::ZERO,
                },
                0,
            );
        }
    };
    pdf.update(cx, |pdf, _| {
        let mut surface = Surface::new(true, 66, 100);
        surface.set_frame(pdf.frame.0.max(274.), pdf.frame.1.max(560.), 1., 9.);
        surface.opening(DOC);
        surface.reply(
            Reply::Opened {
                doc: DOC,
                sizes: vec![(792., 396.); PAGES],
                read: PAGES,
            },
            0,
        );
        render_pages(&mut surface);
        pdf.surface = surface;
    });
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(cx);
    pdf.update(cx, |pdf, _| render_pages(&mut pdf.surface));
    draw(cx);
    let count = |cx: &VisualTestContext| pdf.read_with(cx, |pdf, _| pdf.surface.counters.asked);
    let before = count(cx);
    let width = pdf.read_with(cx, |pdf, _| {
        assert!(pdf.surface.shown_page().is_some());
        assert_eq!(pdf.drawn_pages().count(), PAGES);
        pdf.surface.render_width
    });
    drag_without_raster_work(cx, true, count);
    drag_without_raster_work(cx, false, count);
    assert!(pdf.read_with(cx, |pdf, _| pdf.surface.render_width < width));
    assert_eq!(count(cx), before + PAGES);
    draw(cx);
    assert_eq!(count(cx), before + PAGES);
}

#[gpui::test]
fn list_preview_divider_defers_live_model_rasters_until_release(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    load(
        &shell,
        cx,
        "part.stl",
        "application-octet-stream",
        "3D model",
    );
    let model = mount(&shell, cx, |child| match child {
        Mounted::Model(model) => Some(model.clone()),
        _ => None,
    });
    model.update(cx, |model, _| {
        let scene = Scene {
            positions: vec![[0., 0., 0.], [60., 0., 0.], [0., 40., 0.], [0., 0., 20.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
            ..Default::default()
        };
        let palette = Palette {
            ground: [0.; 3],
            foreground: [1.; 3],
            muted: [0.4; 3],
            frame: [0.5; 3],
        };
        model
            .live
            .borrow_mut()
            .set(Some(Model::build(scene, 0, palette).unwrap()), false);
        model.phase = Phase::Ready;
    });
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(cx);
    draw(cx);
    let count = |cx: &VisualTestContext| {
        model.read_with(cx, |model, _| model.live.borrow().counters.rasters)
    };
    model.read_with(cx, |model, _| {
        assert!(model.presented.borrow().image.is_some());
        assert!(!model.live.borrow().thumbnail);
    });
    let before = count(cx);
    assert!(before > 0);
    drag_without_raster_work(cx, true, count);
    drag_without_raster_work(cx, false, count);
    assert_eq!(count(cx), before + 1);
    draw(cx);
    assert_eq!(count(cx), before + 1);
}
