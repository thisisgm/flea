use super::{
    super::{answer, file, meta},
    draw, land, open, sent,
};
use crate::{
    g2::{
        doc_preview::{render::Reply, surface::Surface, PdfView},
        model_preview::{live::Model, Phase},
    },
    state::Shell,
    window::selection_preview::{docs::Doc, Frame, Mounted},
};
use flea::{
    ui_logic_doc_preview::office::State,
    ui_logic_model_preview::{color::Palette, scene::Scene},
};
use gpui::{
    point, px, Entity, Modifiers, MouseButton, RenderImage, TestAppContext, VisualTestContext,
};
use std::{sync::Arc, time::Duration};

fn load(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str, icon: &str, kind: &str) {
    crate::g2::doc_preview::render::without_threads(|| load_fixture(shell, cx, name, icon, kind));
}

fn load_fixture(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    name: &str,
    icon: &str,
    kind: &str,
) {
    cx.scheduler().allow_parking();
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
    distances: [f32; 3],
    count: impl Fn(&mut VisualTestContext) -> usize,
) {
    let divider = cx.debug_bounds("list-preview-divider").unwrap();
    let start = divider.center();
    let before = count(cx);
    let mut end = start;
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for distance in distances {
        end = point(start.x + px(distance), start.y);
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        draw(cx);
        assert_ne!(cx.debug_bounds("list-preview-divider"), Some(divider));
        assert_eq!(count(cx), before, "raster work during drag at {distance}px");
    }
    if cancel {
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(cx.debug_bounds("list-preview-divider"), Some(divider));
        assert_eq!(count(cx), before, "raster work on Escape");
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
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    load(
        &shell,
        &mut cx,
        "pages.pdf",
        "application-pdf",
        "PDF document",
    );
    let pdf = mount(&shell, &cx, |child| match child {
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
    pdf.update(&mut cx, |pdf, _| {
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
    cx.advance_clock(Duration::from_millis(200));
    draw(&mut cx);
    pdf.update(&mut cx, |pdf, _| render_pages(&mut pdf.surface));
    draw(&mut cx);
    let count = |cx: &mut VisualTestContext| pdf.read_with(cx, |pdf, _| pdf.surface.counters.asked);
    let before = count(&mut cx);
    let width = pdf.read_with(&cx, |pdf, _| {
        assert!(pdf.surface.shown_page().is_some());
        assert_eq!(pdf.drawn_pages().count(), PAGES);
        pdf.surface.render_width
    });
    drag_without_raster_work(&mut cx, true, [32., 63., 94.], count);
    drag_without_raster_work(&mut cx, false, [32., 63., 94.], count);
    assert!(pdf.read_with(&cx, |pdf, _| pdf.surface.render_width < width));
    assert_eq!(count(&mut cx), before + PAGES);
    draw(&mut cx);
    assert_eq!(count(&mut cx), before + PAGES);
}

fn render_requested_pages(surface: &mut Surface) {
    let doc = surface.doc.unwrap();
    for (page, width) in surface.inflight.clone() {
        surface.reply(
            Reply::Rendered {
                doc,
                page,
                width,
                image: Arc::new(RenderImage::from_bgra(1, 1, vec![255; 4]).unwrap()),
                took: Duration::ZERO,
            },
            0,
        );
    }
}

fn open_pages(surface: &mut Surface, sizes: Vec<(f64, f64)>) {
    let doc = 92;
    surface.opening(doc);
    surface.reply(
        Reply::Opened {
            doc,
            read: sizes.len(),
            sizes,
        },
        0,
    );
    render_requested_pages(surface);
}

fn settle_pages(pdf: &Entity<PdfView>, cx: &mut VisualTestContext) {
    cx.advance_clock(Duration::from_millis(200));
    draw(cx);
    pdf.update(cx, |pdf, _| render_requested_pages(&mut pdf.surface));
    draw(cx);
    assert!(pdf.read_with(cx, |pdf, _| pdf.surface.shown_page().is_some()));
}

#[gpui::test]
fn list_preview_divider_defers_office_page_requests_until_release(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    load(
        &shell,
        &mut cx,
        "report.docx",
        "x-office-document",
        "Word document",
    );
    let office = mount(&shell, &cx, |child| match child {
        Mounted::Doc(Doc::Office(office)) => Some(office.clone()),
        _ => None,
    });
    let pdf = office.update(&mut cx, |office, cx| {
        office.office.state = State::Ready;
        cx.notify();
        office.pdf.clone()
    });
    draw(&mut cx);
    pdf.update(&mut cx, |pdf, _| {
        assert!(!pdf.surface.continuous);
        assert!(pdf.surface.width > 0.);
        open_pages(&mut pdf.surface, vec![(792., 396.)]);
    });
    settle_pages(&pdf, &mut cx);
    assert!(cx.debug_bounds("column-preview-fact-0").is_some());
    let count = |cx: &mut VisualTestContext| pdf.read_with(cx, |pdf, _| pdf.surface.counters.asked);
    let before = count(&mut cx);
    let width = pdf.read_with(&cx, |pdf, _| pdf.surface.render_width);
    drag_without_raster_work(&mut cx, true, [32., 63., 94.], count);
    drag_without_raster_work(&mut cx, false, [32., 63., 94.], count);
    assert!(pdf.read_with(&cx, |pdf, _| pdf.surface.render_width < width));
    draw(&mut cx);
    assert_eq!(count(&mut cx), before + 1);
}

#[gpui::test]
fn list_preview_divider_defers_compact_pdf_facts_until_release(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(
        cx,
        r#""view":"list","preview":{"list":true,"listWidth":15}"#,
    );
    load(
        &shell,
        &mut cx,
        "pages.pdf",
        "application-pdf",
        "Portable Document Format (PDF) document preview",
    );
    let pdf = mount(&shell, &cx, |child| match child {
        Mounted::Pdf(pdf) => Some(pdf.clone()),
        _ => None,
    });
    draw(&mut cx);
    let frame = cx.debug_bounds("column-preview-frame").unwrap();
    let facts = cx.debug_bounds("column-preview-facts").unwrap();
    let row = cx.debug_bounds("column-preview-fact-0").unwrap();
    let extra = f64::from(facts.size.height - row.size.height);
    assert!(extra > 0.);
    pdf.update(&mut cx, |pdf, _| {
        let mut surface = Surface::new(true, 66, 100);
        let width = f64::from(frame.size.width) - 2.;
        let height = f64::from(frame.size.height) - 2.;
        let gap = f64::from(pdf.metrics.gap);
        surface.set_frame(width, height, 1., gap);
        // Put page two within reach if the facts collapse at the drag-start width.
        let page_height = 1.5 * (height + extra / 2.) - gap;
        open_pages(&mut surface, vec![(width, page_height); 6]);
        pdf.surface = surface;
    });
    settle_pages(&pdf, &mut cx);
    let facts = cx.debug_bounds("column-preview-facts").unwrap();
    let read = |cx: &mut VisualTestContext| {
        pdf.read_with(cx, |pdf, _| {
            let surface = &pdf.surface;
            (
                surface.counters.asked,
                surface.render_width,
                surface.view_height,
            )
        })
    };
    let (before, width, height) = read(&mut cx);
    pdf.read_with(&cx, |pdf, _| {
        assert_eq!(pdf.surface.slots.len(), 1);
        assert!(pdf.surface.cache.exact(0, width).is_some());
    });
    let count = |cx: &mut VisualTestContext| {
        let actual_facts = cx.debug_bounds("column-preview-facts").unwrap();
        assert_eq!(actual_facts.size.height, facts.size.height);
        let (asked, _, actual_height) = read(cx);
        assert_eq!(actual_height, height);
        assert!(pdf.read_with(cx, |pdf, _| pdf.surface.cache.exact(0, width).is_some()));
        asked
    };
    drag_without_raster_work(&mut cx, true, [-360., -40., -360.], count);
    drag_without_raster_work(&mut cx, false, [-360., -40., -360.], count);
    draw(&mut cx);
    let (asked, final_width, final_height) = read(&mut cx);
    assert!(final_width > width && final_height > height);
    let final_facts = cx.debug_bounds("column-preview-facts").unwrap();
    assert_eq!(final_facts.size.height, row.size.height);
    assert_eq!(asked, before + 1);
}

#[gpui::test]
fn list_preview_divider_defers_live_model_rasters_until_release(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    load(
        &shell,
        &mut cx,
        "part.stl",
        "application-octet-stream",
        "3D model",
    );
    let model = mount(&shell, &cx, |child| match child {
        Mounted::Model(model) => Some(model.clone()),
        _ => None,
    });
    model.update(&mut cx, |model, _| {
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
    cx.advance_clock(Duration::from_millis(200));
    draw(&mut cx);
    draw(&mut cx);
    let count = |cx: &mut VisualTestContext| {
        model.read_with(cx, |model, _| model.live.borrow().counters.rasters)
    };
    model.read_with(&cx, |model, _| {
        assert!(model.presented.borrow().image.is_some());
        assert!(!model.live.borrow().thumbnail);
    });
    let before = count(&mut cx);
    assert!(before > 0);
    drag_without_raster_work(&mut cx, true, [32., 63., 94.], count);
    drag_without_raster_work(&mut cx, false, [32., 63., 94.], count);
    assert_eq!(count(&mut cx), before + 1);
    draw(&mut cx);
    assert_eq!(count(&mut cx), before + 1);
}

// The column names a missing sandbox as the card does, and any other failed open as before.
#[gpui::test]
fn list_preview_pdf_failure_names_a_missing_sandbox(cx: &mut TestAppContext) {
    use crate::g2::doc_preview::poppler::Failure;
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    load(
        &shell,
        &mut cx,
        "pages.pdf",
        "application-pdf",
        "PDF document",
    );
    let pdf = mount(&shell, &cx, |child| match child {
        Mounted::Pdf(pdf) => Some(pdf.clone()),
        _ => None,
    });
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.advance_clock(Duration::from_millis(200));
            draw(cx);
        }
    };
    for (failure, key) in [
        (Failure::NoSandbox, "actions.preview.no_sandbox"),
        (Failure::Unreadable, "document.pdf_unreadable"),
    ] {
        pdf.update(&mut cx, |pdf, cx| {
            let doc = 93;
            let mut surface = Surface::new(true, 66, 100);
            surface.opening(doc);
            surface.reply(Reply::OpenFailed { doc, failure }, 0);
            pdf.surface = surface;
            cx.notify();
        });
        settle(&mut cx);
        shell.read_with(&cx, |shell, cx| {
            let preview = shell.selection_preview(0).unwrap().read(cx);
            let frame = preview.drawn.as_ref().expect("a failed PDF is drawn");
            let drawn = preview.failure(frame, cx);
            assert_eq!(drawn, Some(shell.locale.catalog.tr(key)));
        });
    }
}
