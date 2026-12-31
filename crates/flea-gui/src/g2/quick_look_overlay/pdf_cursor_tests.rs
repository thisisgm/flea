//! Quick Look cursor Up/Down follow vs zoomed scroll on PDF and Office page previews.
use super::super::{
    doc::{Doc, View},
    Hit, QuickLook, Subject,
};
use crate::g2::doc_preview::{
    csv::{TableFace, TablePalette},
    office::OfficeView,
    render, Metrics, Palette, PdfView,
};
use flea::ui_logic_doc_preview::{office::State as OfficeState, pdf::ZOOM_MIN};
use flea::ui_logic_preview_core::{keys::Command, kinds::State, rect::Shape};
use gpui::{font, px, AppContext, Entity, Hsla, TestAppContext, VisualTestContext};
use std::sync::Arc;

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
}

fn metrics() -> Metrics {
    Metrics {
        gap: 9.,
        margin: 28.,
        row_height: 28.,
    }
}

fn palette() -> Palette {
    Palette {
        background: Hsla::default(),
    }
}

fn open_pdf(
    cx: &mut TestAppContext,
    pages: usize,
) -> (Entity<QuickLook>, Entity<PdfView>, VisualTestContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let pdf = cx.new(|cx| {
        let mut pdf = PdfView::new(false, palette(), metrics(), cx);
        pdf.surface.sizes = vec![(440., 1100.); pages];
        pdf
    });
    let doc = Doc {
        view: View::Pdf(pdf.clone()),
        path: "/files/book.pdf".into(),
        page: 0,
    };
    look.update(&mut cx, |look, cx| {
        look.open(
            Subject {
                name: "book.pdf".into(),
                hidden: false,
                icon: "application-pdf".into(),
                mode: 0o100644,
                state: State::Pdf,
                shape: Shape::unknown(State::Pdf),
                body: super::super::Body::Doc(doc),
            },
            true,
            cx,
        );
    });
    draw(&mut cx);
    (look, pdf, cx)
}

fn open_office_pages(
    cx: &mut TestAppContext,
) -> (
    Entity<QuickLook>,
    Entity<OfficeView>,
    Entity<PdfView>,
    VisualTestContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let office = cx.new(|cx| {
        let mut view = OfficeView::new(
            true,
            palette(),
            metrics(),
            TableFace {
                font: font("JetBrains Mono"),
                caption: px(12.),
                line: 16.,
                row_padding_x: 14.,
                hairline: 1.,
            },
            TablePalette {
                foreground: Hsla::default(),
                bright: Hsla::default(),
                muted: Hsla::default(),
            },
            cx,
        );
        view.office.path = "/files/report.docx".into();
        view.office.state = OfficeState::Ready;
        view.pdf.update(cx, |pdf, _| {
            pdf.surface.sizes = vec![(440., 1100.); 3];
        });
        view
    });
    let pdf = office.read_with(&cx, |view, _| view.pdf.clone());
    let doc = Doc {
        view: View::Office(office.clone()),
        path: "/files/report.docx".into(),
        page: 0,
    };
    look.update(&mut cx, |look, cx| {
        look.open(
            Subject {
                name: "report.docx".into(),
                hidden: false,
                icon: "x-office-document".into(),
                mode: 0o100644,
                state: State::Pdf,
                shape: Shape::unknown(State::Pdf),
                body: super::super::Body::Doc(doc),
            },
            true,
            cx,
        );
    });
    draw(&mut cx);
    (look, office, pdf, cx)
}

fn assert_page_turns(look: &Entity<QuickLook>, pdf: &Entity<PdfView>, cx: &mut VisualTestContext) {
    pdf.update(cx, |pdf, _| pdf.surface.page = 0);
    for (action, want) in [
        ("seekForward", 1),
        ("pageDown", 2),
        ("seekBack", 1),
        ("pageUp", 0),
        ("previewPageForward", 1),
        ("previewPageBack", 0),
    ] {
        let cmd = look.update(cx, |look, cx| look.action(action, cx));
        assert_eq!(cmd, Command::Nothing, "{action} stays inside the document");
        assert_eq!(
            pdf.read_with(cx, |pdf, _| pdf.surface.page),
            want,
            "{action} turns to page {want}"
        );
    }
}

#[gpui::test]
fn fitted_pdf_follows_listing_and_keeps_page_turns(cx: &mut TestAppContext) {
    render::without_threads(|| {
        let (look, pdf, mut cx) = open_pdf(cx, 3);
        assert_eq!(
            pdf.read_with(&cx, |pdf, _| pdf.viewer.as_ref().unwrap().zoom),
            ZOOM_MIN
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1),
            "fitted Quick Look PDF steps to next file on cursorDown"
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1),
            "fitted Quick Look PDF steps to previous file on cursorUp"
        );
        assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.pan.1), 0.);
        assert_page_turns(&look, &pdf, &mut cx);
        cx.update(|window, _| window.remove_window());
    });
}

#[gpui::test]
fn empty_and_failed_pdf_at_fit_follows_listing(cx: &mut TestAppContext) {
    render::without_threads(|| {
        let (look, pdf, mut cx) = open_pdf(cx, 0);
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1)
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1)
        );
        pdf.update(&mut cx, |pdf, cx| {
            pdf.surface.page_failed = true;
            cx.notify();
        });
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1)
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1)
        );
        cx.update(|window, _| window.remove_window());
    });
}

#[gpui::test]
fn zoomed_pdf_scrolls_and_zoom_out_resumes_follow(cx: &mut TestAppContext) {
    render::without_threads(|| {
        let (look, pdf, mut cx) = open_pdf(cx, 3);
        assert!(pdf.read_with(&cx, |pdf, _| pdf.frame.1 > 0.));

        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("zoomIn", cx)),
            Command::Nothing
        );
        draw(&mut cx);
        assert!(pdf.read_with(&cx, |pdf, _| pdf.viewer.as_ref().unwrap().zoom > ZOOM_MIN));
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Nothing,
            "zoomed PDF consumes cursorDown to scroll"
        );
        assert!(
            pdf.read_with(&cx, |pdf, _| pdf.pan.1 > 0.),
            "zoomed PDF scrolls vertically on cursorDown"
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Nothing
        );
        assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.pan.1), 0.);
        assert_page_turns(&look, &pdf, &mut cx);

        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("zoomOut", cx)),
            Command::Nothing
        );
        draw(&mut cx);
        assert_eq!(
            pdf.read_with(&cx, |pdf, _| pdf.viewer.as_ref().unwrap().zoom),
            ZOOM_MIN
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1),
            "zooming back to fit restores cursorDown follow"
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1),
            "zooming back to fit restores cursorUp follow"
        );

        // Strip controls (+/-) follow the same fitted vs zoomed rule.
        look.update(&mut cx, |look, cx| look.activate(Hit::Strip(3), cx));
        draw(&mut cx);
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Nothing
        );
        assert!(pdf.read_with(&cx, |pdf, _| pdf.pan.1 > 0.));
        look.update(&mut cx, |look, cx| look.activate(Hit::Strip(2), cx));
        draw(&mut cx);
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1)
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1)
        );
        cx.update(|window, _| window.remove_window());
    });
}

#[gpui::test]
fn office_pages_follow_when_fitted_and_scroll_when_zoomed(cx: &mut TestAppContext) {
    render::without_threads(|| {
        let (look, office, pdf, mut cx) = open_office_pages(cx);
        assert!(office.read_with(&cx, |view, _| !view.office.wants_sheets()));
        assert!(pdf.read_with(&cx, |pdf, _| pdf.frame.1 > 0.));

        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1),
            "fitted Office page preview follows listing on cursorDown"
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1),
            "fitted Office page preview follows listing on cursorUp"
        );
        assert_page_turns(&look, &pdf, &mut cx);

        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("zoomIn", cx)),
            Command::Nothing
        );
        draw(&mut cx);
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Nothing,
            "zoomed Office page preview scrolls instead of following"
        );
        assert!(pdf.read_with(&cx, |pdf, _| pdf.pan.1 > 0.));
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Nothing
        );
        assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.pan.1), 0.);

        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("zoomOut", cx)),
            Command::Nothing
        );
        draw(&mut cx);
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorDown", cx)),
            Command::Follow(1)
        );
        assert_eq!(
            look.update(&mut cx, |look, cx| look.action("cursorUp", cx)),
            Command::Follow(-1)
        );
        cx.update(|window, _| window.remove_window());
    });
}
