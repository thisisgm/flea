use super::*;
use crate::g2::doc_preview::render::{self, Reply};
use crate::window::dispatch::test_shell;
use gpui::{AppContext, TestAppContext};

const PREVIEW_GAP: f32 = 8.;
const PREVIEW_MARGIN: f32 = 8.;
const PREVIEW_ROW_HEIGHT: f32 = 20.;
const PDF_DOC_ID: u64 = 41;
const PDF_PAGE_POINTS: (f64, f64) = (200., 200.);
const PDF_PAGE_COUNT: usize = 9;
const PAGE_BYTES_BEFORE_TRAILING_NEWLINE: usize = 1024 * 1024 - 1;
const INITIAL_PAGE_READ: usize = 1;
const INITIAL_TIME: u64 = 0;

fn with_pdf_copy_limit(
    cx: &mut TestAppContext,
    reset: impl FnOnce(&mut PdfView, &mut Window, &mut Context<PdfView>),
) {
    render::without_threads(|| {
        let (shell, cx) = test_shell::open_root(cx, "omarchy");
        let pdf = cx.update(|window, cx| {
            cx.new(|cx| {
                let mut pdf = PdfView::new(
                    false,
                    Palette {
                        background: crate::palette::Theme::default().background,
                    },
                    Metrics {
                        gap: PREVIEW_GAP,
                        margin: PREVIEW_MARGIN,
                        row_height: PREVIEW_ROW_HEIGHT,
                    },
                    cx,
                );
                pdf.selection_footer.mount(window, cx);
                pdf.surface.opening(PDF_DOC_ID);
                pdf.surface.reply(
                    Reply::Opened {
                        doc: PDF_DOC_ID,
                        sizes: vec![PDF_PAGE_POINTS; PDF_PAGE_COUNT],
                        read: INITIAL_PAGE_READ,
                    },
                    INITIAL_TIME,
                );
                pdf.select_all_text(window, cx);
                for page in 0..PDF_PAGE_COUNT {
                    pdf.test_reply_copy_page(page, PAGE_BYTES_BEFORE_TRAILING_NEWLINE, cx);
                }
                pdf
            })
        });
        let footer = |cx: &mut gpui::VisualTestContext| {
            shell.update(cx, |shell, cx| {
                shell
                    .footer(cx)
                    .read(cx)
                    .message_line()
                    .read(cx)
                    .drawn()
                    .primary
                    .to_string()
            })
        };
        assert_eq!(footer(cx), "PDF selection exceeds the 8 MiB copy limit.");
        cx.update(|window, cx| {
            pdf.update(cx, |pdf, cx| {
                assert!(pdf.test_copy_limited() && pdf.test_text_engaged());
                reset(pdf, window, cx);
                assert!(!pdf.test_copy_limited() && !pdf.test_text_engaged());
            });
        });
        assert!(footer(cx).is_empty());
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    });
}

#[gpui::test]
fn close_withdraws_the_pdf_copy_limit(cx: &mut TestAppContext) {
    with_pdf_copy_limit(cx, |pdf, _, cx| pdf.close(cx));
}

#[gpui::test]
fn set_path_withdraws_the_pdf_copy_limit(cx: &mut TestAppContext) {
    with_pdf_copy_limit(cx, |pdf, window, cx| {
        pdf.set_path("/next.pdf", window, cx);
    });
}

#[gpui::test]
fn open_command_withdraws_the_pdf_copy_limit(cx: &mut TestAppContext) {
    with_pdf_copy_limit(cx, |pdf, _, cx| {
        pdf.surface.set_path("/next.pdf", INITIAL_TIME);
        pdf.surface.set_active(true, INITIAL_TIME);
        let due = pdf.surface.next_deadline().expect("open scheduled");
        assert!(pdf.surface.tick(due));
        assert!(pdf.test_copy_limited());
        pdf.flush(cx);
        assert!(pdf.surface.doc.is_some());
        assert_ne!(pdf.surface.doc, Some(PDF_DOC_ID));
    });
}
