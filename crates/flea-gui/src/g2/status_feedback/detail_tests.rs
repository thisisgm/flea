use super::hero_tests::{english, frame};
use super::line::{MessageLine, DETAIL_LINE};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{
    div, point, prelude::*, px, size, Context, Entity, Render, Subscription, TestAppContext,
    TextRun, VisualTestContext, Window,
};
use std::sync::Arc;

/// The status composition's part of the seam: the strip, then the detail under it, redrawn when the lane changes.
struct Strip {
    line: Entity<MessageLine>,
    _watch: Subscription,
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(px(27.)).child(self.line.clone()))
            .children(self.line.read(cx).detail(window, cx))
    }
}

fn say_error(cx: &mut TestAppContext, line: &Entity<MessageLine>, detail: &str) {
    cx.update(|cx| {
        line.update(cx, |line, cx| {
            line.update(cx, |m, now| {
                m.say("Copy failed.", true, detail, Hint::None, now)
            })
        })
    });
}

/// StatusBar.qml draws an error's detail under the strip, wrapped in the caption size and capped at a third of the window.
#[gpui::test]
fn an_error_detail_is_drawn_wrapped_and_capped_at_a_third_of_the_window(cx: &mut TestAppContext) {
    let catalog = Arc::new(english());
    cx.update(|cx| cx.set_global(crate::list::Typeface::omarchy_default()));
    let handle = cx.add_window(|_, cx| {
        let line = cx.new(|cx| MessageLine::new("default", catalog, cx));
        let _watch = cx.observe(&line, |_, _, cx| cx.notify());
        Strip { line, _watch }
    });
    let line = handle.update(cx, |strip, _, _| strip.line.clone()).unwrap();
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(size(px(400.), px(300.)));
    say_error(
        cx,
        &line,
        &"rsync: write failed on /mnt/nas/a.bin: No space left on device (28) ".repeat(40),
    );
    frame(cx, handle);
    frame(cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let detail = vcx.debug_bounds("fb1-detail").expect("the detail is drawn");
    assert_eq!((detail.origin.y, detail.size.width), (px(27.), px(400.)));
    assert_eq!(
        detail.size.height,
        px(100.),
        "a long detail stops at a third of the window and scrolls"
    );
    let text = vcx
        .debug_bounds("fb1-detail-text")
        .expect("the detail text is drawn");
    assert_eq!(
        (
            text.origin.x - detail.origin.x,
            text.origin.y - detail.origin.y,
            text.size.width
        ),
        (px(14.), px(7.), px(400. - 28.))
    );
    assert!(text.size.height > px(100.), "the text wraps past the cap");
    say_error(cx, &line, "disk full");
    cx.update(|cx| line.update(cx, |line, cx| line.update(cx, |m, now| m.dismiss(now))));
    frame(cx, handle);
    let short = VisualTestContext::from_window(handle.into(), cx)
        .debug_bounds("fb1-detail")
        .expect("the second error's detail");
    assert_eq!(
        short.size.height,
        px(7. + 16. + 7.),
        "one line of detail between the row padding"
    );
    cx.update(|cx| line.update(cx, |line, cx| line.update(cx, |m, now| m.dismiss(now))));
    frame(cx, handle);
    assert!(
        VisualTestContext::from_window(handle.into(), cx)
            .debug_bounds("fb1-detail")
            .is_none(),
        "no error, no detail"
    );
}

#[path = "detail_typography_tests.rs"]
pub(super) mod typography;

#[test]
fn shape_text_keeps_trailing_spaces_on_the_rtl_row() {
    let mut cx = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build();
    let (shell, mut cx) = crate::window::dispatch::test_shell::open_root(&mut cx, "default");
    cx.update(|window, app| {
        let face = shell.read(app).active_typeface();
        let shaper = window.text_system();
        let first_row = "\u{05e9}\u{05dc}\u{05d5}\u{05dd}  ";
        let word = first_row.trim_end();
        let text = format!("{first_row}x");
        let len = text.len();
        let run = |len| TextRun {
            len,
            font: face.font.clone(),
            ..TextRun::default()
        };
        let width = shaper
            .layout_line(word, face.caption, &[run(word.len())], None)
            .width
            + px(0.5);
        let lines = shaper
            .shape_text(text.into(), face.caption, &[run(len)], Some(width), None)
            .unwrap();
        let [line] = lines.as_slice() else {
            panic!("expected one paragraph");
        };
        let height = px(DETAIL_LINE);
        assert_eq!(line.size(height).height, height * 2.);
        let start = line.position_for_index(0, height).unwrap();
        let wrap = line.position_for_index(first_row.len(), height).unwrap();
        assert_eq!(wrap, point(px(0.), px(0.)));
        assert!(start.x > width, "the hanging spaces keep their advance");
        assert_eq!(
            line.index_for_position(point(px(-1.), px(0.)), height),
            Err(first_row.len()),
        );
        assert_eq!(line.position_for_index(len, height).unwrap().y, height);
    });
}
