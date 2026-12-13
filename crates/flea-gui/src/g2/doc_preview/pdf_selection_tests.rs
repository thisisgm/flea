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
            false,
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

#[test]
fn r2_pdf_select_all_bounds_geometry_and_releases_on_escape_blur_or_hide() {
    use crate::g2::doc_preview::selection;
    const COUNT: usize = 12;
    run(
        |_, cx| mounted_pdf(COUNT, cx),
        |view, cx| {
            for reset in 0..3 {
                let at = view.read_with(cx, |view, _| {
                    let (x, y, w, h) = view.single_rect().expect("drawn PDF");
                    point(px((x + 0.2 * w) as f32), px((y + 0.15 * h) as f32))
                });
                cx.simulate_click(at, gpui::Modifiers::none());
                cx.update(|_, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string("pending PDF".into()))
                });
                cx.simulate_keystrokes("ctrl-a ctrl-c");
                for page in 0..COUNT {
                    view.update(cx, |view, cx| {
                        assert!(
                            view.text.requested.contains(&page),
                            "missing sequential request {page}"
                        );
                        let bounds = Rectangle {
                            x1: 10.,
                            y1: 10.,
                            x2: 20.,
                            y2: 20.,
                        };
                        view.text_answered(
                            page,
                            Some(PageText {
                                text: format!("page {page}"),
                                points: (100., 100.),
                                boxes: vec![bounds; 32_768],
                            }),
                            cx,
                        );
                        assert!(view.text.pages.len() <= 4);
                        assert!(view.text.pages.bytes() <= geometry::BYTES);
                    });
                }
                let expected = (0..COUNT)
                    .map(|page| format!("page {page}\n"))
                    .collect::<String>();
                assert_eq!(clipboard(cx).as_deref(), Some(expected.as_str()));
                match reset {
                    0 => cx.simulate_keystrokes("escape"),
                    1 => cx.update(selection::blur),
                    _ => cx.update(|window, cx| {
                        view.update(cx, |view, cx| view.set_active(false, window, cx))
                    }),
                }
                view.read_with(cx, |view, _| {
                    assert!(view.text.pages.is_empty());
                    assert!(view.text.selection.chunks.is_empty());
                    assert!(view.text.requested.is_empty());
                    assert!(!view.text.selection.engaged() && !view.text.selection.waiting());
                    assert_eq!(view.text.copy_bytes, 0);
                });
            }
        },
    );
}

#[test]
fn r2_idle_pdf_mouse_down_out_emits_no_notification() {
    use crate::g2::doc_preview::selection::tests::mounted::{assert_idle_click_silent, run_inset};
    run_inset(
        |_, cx| mounted_pdf(1, cx),
        |view, cx| assert_idle_click_silent(&view, cx),
    );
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
