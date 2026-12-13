use super::*;
use crate::g2::doc_preview::{
    poppler::Document,
    render,
    selection::tests::mounted::{clipboard, drag_points, run},
    Metrics, Palette,
};
use gpui::{px, size, RenderImage};
use std::{
    fmt::Write as _,
    io::Write as _,
    os::fd::{AsRawFd, FromRawFd},
    sync::Arc,
    time::Duration,
};

extern "C" {
    fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
}

fn text_pdf() -> std::fs::File {
    let mut pdf = "%PDF-1.4\n".to_owned();
    let stream = "BT /F1 16 Tf 20 110 Td (Alpha beta) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 150] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
    ];
    let mut positions = Vec::new();
    for (idx, object) in objects.iter().enumerate() {
        positions.push(pdf.len());
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", idx + 1).expect("write object");
    }
    let xref = pdf.len();
    pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
    for offset in positions {
        writeln!(pdf, "{offset:010} 00000 n ").expect("write offset");
    }
    write!(
        pdf,
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )
    .expect("write trailer");
    // SAFETY: The kernel returns a new descriptor on success and the name is NUL-terminated.
    let fd = unsafe { memfd_create(c"flea-preview-text".as_ptr(), 1) };
    assert!(fd >= 0);
    // SAFETY: fd is valid and owned by this test after memfd_create.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(pdf.as_bytes()).expect("write fixture PDF");
    file
}

#[test]
fn poppler_worker_extracts_text_and_maps_top_origin_coordinates() {
    super::super::poppler::available().expect("Poppler is required for PDF selection proof");
    let file = text_pdf();
    let path = format!("/proc/self/fd/{}", file.as_raw_fd());
    let renderer = render::Renderer::spawn();
    let doc = renderer.open(path.clone().into(), false);
    renderer.text(doc, 0);
    let Reply::Opened { doc: opened, .. } = renderer.replies.recv_blocking().expect("open reply")
    else {
        panic!("fixture PDF opened");
    };
    assert_eq!(opened, doc);
    let Reply::Text {
        page: 0,
        text: Some(text),
        ..
    } = renderer.replies.recv_blocking().expect("text reply")
    else {
        panic!("Poppler returned text");
    };
    assert_eq!(text.text, "Alpha beta");
    assert_eq!(text.boxes.len(), text.text.chars().count());
    let page = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(300.)));
    let first = rect_on_page(page, text.points, text.boxes[0]).expect("first letter");
    assert!((f32::from(first.left()) - 50.).abs() < 1.);
    assert!((75. ..110.).contains(&f32::from(first.top())));
    let document = Document::open(path.as_ref()).expect("reopen PDF");
    assert!(document.page_text(1).is_none());
}

#[test]
fn pdf_mounted_drag_select_all_escape_and_missing_layout() {
    run(
        |_, cx| mounted_pdf(1, cx),
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| {
                let (x, y, w, h) = view.single_rect().expect("drawn PDF");
                let pos = |u: f64| point(px((x + u * w) as f32), px((y + 0.15 * h) as f32));
                (pos(0.10), pos(0.30))
            });
            view.read_with(cx, |view, _| {
                assert!(view.text.pages.is_empty() && view.text.requested.is_empty())
            });
            drag_points(start, end, cx);
            view.read_with(cx, |view, _| assert!(view.text.requested.contains(&0)));
            view.update(cx, |view, cx| {
                view.apply(
                    Reply::Text {
                        doc: 1,
                        page: 0,
                        text: Some(PageText {
                            text: "AB".into(),
                            points: (100., 100.),
                            boxes: vec![
                                Rectangle {
                                    x1: 10.,
                                    x2: 20.,
                                    y1: 10.,
                                    y2: 20.,
                                },
                                Rectangle {
                                    x1: 20.,
                                    x2: 30.,
                                    y1: 10.,
                                    y2: 20.,
                                },
                            ],
                        }),
                    },
                    cx,
                )
            });
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("AB"));
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("AB\n"));
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |view, _| assert!(view.text.selection.range().is_none()));
            view.update(cx, |view, cx| {
                view.text.requested.insert(0);
                view.apply(
                    Reply::Text {
                        doc: 1,
                        page: 0,
                        text: Some(PageText {
                            text: "No boxes".into(),
                            points: (100., 100.),
                            boxes: Vec::new(),
                        }),
                    },
                    cx,
                )
            });
            drag_points(start, end, cx);
            view.read_with(cx, |view, _| {
                assert!(view.text.selection.range().is_none());
                assert!(view.text.selection.engaged());
            });
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("no layout sentinel".into()))
            });
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("No boxes\n"));
        },
    );
}

fn mounted_pdf(pages: usize, cx: &mut Context<PdfView>) -> PdfView {
    render::without_threads(|| {
        let mut view = PdfView::new(
            pages > 1,
            Palette {
                background: Hsla::default(),
            },
            Metrics {
                gap: 9.,
                margin: 0.,
                row_height: 20.,
            },
            cx,
        );
        view.surface.opening(1);
        view.apply(
            Reply::Opened {
                doc: 1,
                sizes: vec![(100., 100.); pages],
                read: 1,
            },
            cx,
        );
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(4, 4),
        )]));
        view.apply(
            Reply::Rendered {
                doc: 1,
                page: 0,
                width: 400,
                image,
                took: Duration::ZERO,
            },
            cx,
        );
        view
    })
}

impl PdfView {
    pub(crate) fn test_page_center(&self) -> Point<Pixels> {
        let (x, y, w, h) = self.single_rect().expect("drawn PDF");
        self.text.frame.origin + point(px((x + w / 2.) as f32), px((y + h / 2.) as f32))
    }

    pub(crate) fn test_reply_without_boxes(
        &mut self,
        doc: u64,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        assert_eq!(self.surface.doc, Some(doc));
        assert!(self.text.requested.contains(&0));
        self.apply(
            Reply::Text {
                doc,
                page: 0,
                text: Some(PageText {
                    text: text.to_owned(),
                    points: (100., 100.),
                    boxes: Vec::new(),
                }),
            },
            cx,
        );
    }

    pub(crate) fn test_text_engaged(&self) -> bool {
        self.text.selection.engaged()
    }
}

fn page_text(text: String, boxes: usize) -> PageText {
    PageText {
        text,
        points: (100., 100.),
        boxes: vec![
            Rectangle {
                x1: 10.,
                x2: 20.,
                y1: 10.,
                y2: 20.
            };
            boxes
        ],
    }
}

fn show_stack_page(view: &mut PdfView, page: usize) {
    let surface = &mut view.surface;
    surface.set_frame(100., 90., 1., 9.);
    surface.scroll_to(surface.layout.tops[page]);
    render_stack_page(surface, page);
}

impl PdfView {
    pub(crate) fn test_stack_point(&self) -> Point<Pixels> {
        let (_, top, height) = self.drawn_pages().next().expect("drawn page");
        self.text.frame.origin + point(px(12.), px((top + height * 0.15).max(1.) as f32))
    }

    pub(crate) fn test_copy_waiting(&self) -> bool {
        self.text.selection.waiting()
    }

    pub(crate) fn test_copy_limited(&self) -> bool {
        self.text.copy_limited.is_some()
    }
}

#[test]
fn r6_pdf_drag_prioritizes_deferred_drawn_geometry() {
    drag_between_drawn_pages(false);
}

#[test]
fn r6_pdf_oversized_drag_destination_drops_parked_replay() {
    drag_between_drawn_pages(true);
}

fn drag_between_drawn_pages(oversized: bool) {
    use gpui::{Modifiers, MouseButton};
    const BOXES: usize = 40_000;
    run(
        |_, cx| mounted_pdf(2, cx),
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let surface = &mut view.surface;
                    surface.scroll_to(surface.layout.tops[1] - 50.);
                    for page in 0..2 {
                        render_stack_page(surface, page);
                    }
                    view.request_text(0);
                    view.text_answered(0, Some(window_tests::dense_page_text(BOXES)), cx);
                    if !oversized {
                        view.request_text(1);
                        view.text_answered(1, Some(window_tests::dense_page_text(BOXES)), cx);
                        assert_eq!(view.text.deferred_geometry, BTreeSet::from([1]));
                    }
                });
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let (start, within, destination, end, viewport_top) = view.read_with(cx, |view, _| {
                let rect = |index| {
                    let (_, top, height) = view.drawn_pages().nth(index).expect("drawn page");
                    (top, height)
                };
                let at = |index, x, y| {
                    let (top, height) = rect(index);
                    view.text.frame.origin
                        + point(
                            px(view.surface.width as f32 * x),
                            px((top + height * y) as f32),
                        )
                };
                (
                    at(0, 0.11, 0.95),
                    at(0, 0.29, 0.95),
                    at(1, 0.21, 0.15),
                    at(1, 0.29, 0.15),
                    view.surface.view_top,
                )
            });
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(within, Some(MouseButton::Left), Modifiers::none());
            let last_range = view.read_with(cx, |view, _| {
                view.text.selection.range().expect("within page 0")
            });
            cx.simulate_mouse_move(destination, Some(MouseButton::Left), Modifiers::none());
            view.read_with(cx, |view, _| {
                assert_eq!(view.text.requested, BTreeSet::from([1]));
                assert_eq!(view.text.replay, Some((destination, false)));
            });
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    assert_eq!(view.text.replay, Some((end, true)));
                    let boxes = if oversized {
                        geometry::BYTES / size_of::<Rectangle>() + 1
                    } else {
                        BOXES
                    };
                    view.text_answered(1, Some(window_tests::dense_page_text(boxes)), cx);
                    for _ in 0..3 {
                        view.layout_text(view.text.frame, window, cx);
                        assert!(view.text.requested.is_empty());
                    }
                    assert_eq!(view.drawn_pages().count(), 2);
                    assert_eq!(view.surface.view_top.to_bits(), viewport_top.to_bits());
                    assert!(view.text.replay.is_none());
                    assert!(!view.text.selection.dragging());
                    assert!(view.text.pages.bytes() <= geometry::BYTES);
                    let range = view.text.selection.range().expect("settled range");
                    if oversized {
                        assert_eq!(range, last_range);
                        assert_eq!(view.text.oversized_geometry, BTreeSet::from([1]));
                        assert!(view.text.pages.contains(0));
                        assert!(!view.text.pages.contains(1));
                    } else {
                        assert_eq!(range.end, Position { chunk: 1, byte: 2 });
                        assert_eq!(view.text.deferred_geometry, BTreeSet::from([0]));
                        assert!(!view.text.pages.contains(0));
                        let (page, rect) = view.displayed_text_page(end).expect("drag destination");
                        assert!(view
                            .text
                            .highlight_bands(page, rect)
                            .expect("destination highlight")
                            .next()
                            .is_some());
                    }
                });
            });
            if !oversized {
                cx.simulate_keystrokes("ctrl-c");
                assert!(clipboard(cx).is_some_and(|text| text.ends_with("AB")));
            }
        },
    );
}

#[path = "pdf_selection_window_tests.rs"]
mod window_tests;

use window_tests::render_stack_page;
