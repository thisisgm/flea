use super::*;
use crate::window::dispatch::test_shell::open_root;
use gpui::{AppContext, ClipboardItem, TestAppContext, VisualTestContext};

#[gpui::test]
fn oversized_middle_page_blocks_copy_and_repeats_owned_notice(app: &mut TestAppContext) {
    copy_three_pages(app, ExtractedText::OverLimit, Some(CopyLimit::Bytes));
}

#[gpui::test]
fn unreadable_middle_page_blocks_copy_with_owned_notice(app: &mut TestAppContext) {
    copy_three_pages(app, ExtractedText::Failed, Some(CopyLimit::Unreadable));
}

#[gpui::test]
fn empty_middle_page_copies_other_pages_without_notice(app: &mut TestAppContext) {
    copy_three_pages(app, ExtractedText::Empty, None);
}

fn copy_three_pages(app: &mut TestAppContext, middle: ExtractedText, limit: Option<CopyLimit>) {
    let (shell, mut cx) = open_root(app, "omarchy");
    let pdf = cx.update(|window, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("untouched".into()),
        );
        cx.new(|cx| {
            let mut pdf = mounted_pdf(3, cx);
            pdf.selection_footer.mount(window, cx);
            pdf.select_all_text(window, cx);
            pdf
        })
    });
    cx.simulate_keystrokes("ctrl-c");
    for (page, text) in [
        (0, ExtractedText::Text(page_text("Page one".into(), 0))),
        (1, middle),
        (2, ExtractedText::Text(page_text("Page three".into(), 0))),
    ] {
        pdf.update(&mut cx, |pdf, cx| {
            assert_eq!(
                pdf.text.requested.contains(&page),
                page != 2 || limit.is_none()
            );
            pdf.apply(Reply::Text { doc: 1, page, text }, cx);
        });
    }
    cx.run_until_parked();
    let footer = |cx: &mut VisualTestContext| {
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
    if let Some(limit) = limit {
        pdf.read_with(&cx, |pdf, _| assert_eq!(pdf.text.copy_limited, Some(limit)));
        let message = shell.read_with(&cx, |shell, _| limit.message(&shell.locale.catalog));
        assert_eq!(clipboard(&mut cx).as_deref(), Some("untouched"));
        assert_eq!(footer(&mut cx), message);
        shell.update(&mut cx, |shell, cx| shell.status_note("New notice", cx));
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();
        assert_eq!(clipboard(&mut cx).as_deref(), Some("untouched"));
        assert_eq!(footer(&mut cx), message);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(footer(&mut cx).is_empty());
    } else {
        assert_eq!(
            clipboard(&mut cx).as_deref(),
            Some("Page one\nPage three\n")
        );
        assert!(footer(&mut cx).is_empty());
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
