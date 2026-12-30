//! The mounted unlock input keeps the input method off, refuses composition and never exposes surrounding text.
use super::{
    process::{Handle, Job, Runner},
    view::UnlockView,
};
use gpui::Platform as _;
use gpui::{EntityInputHandler, TestAppContext};
use std::{cell::Cell, rc::Rc, sync::Arc};
#[derive(Default)]
struct Record(Cell<usize>);
impl Runner for Record {
    fn start(&self, _: Job) -> Handle {
        self.0.set(self.0.get() + 1);
        let (handle, _, _) = Handle::probed();
        handle
    }
}
#[gpui::test]
fn i50_dialog_password_private_unlock(cx: &mut TestAppContext) {
    let runner = Rc::new(Record::default());
    let probe = runner.clone();
    let (view, mut cx) = cx.add_window_view(|_, cx| {
        UnlockView::new(Arc::new(crate::test_catalogs::english()), runner, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut cx, |v, w, cx| {
        v.open_for("/dev/test", "Test", 1024, "LUKS", w, cx)
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx);
    });
    view.update_in(&mut cx, |v, w, cx| {
        assert!(!v.accepts_text_input(w, cx));
        v.replace_and_mark_text_in_range(None, "\u{1d11e}猫", Some(2..3), w, cx);
        assert_eq!(v.marked_text_range(w, cx), None);
        assert!(v.host.card.as_ref().unwrap().field.text.is_empty());
        v.replace_text_in_range(None, "\u{1d11e}猫", w, cx);
        let mut adjusted = Some(7..8);
        assert!(v.text_for_range(0..3, &mut adjusted, w, cx).is_none());
        assert_eq!(adjusted, Some(7..8));
        assert!(v
            .host
            .card
            .as_ref()
            .unwrap()
            .field
            .entry
            .copyable()
            .is_none());
    });
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx);
    });
    view.update_in(&mut cx, |v, w, cx| {
        let bounds = v.drawn.borrow().bounds.unwrap();
        let candidate = v.bounds_for_range(0..3, bounds, w, cx).unwrap();
        assert!(candidate.size.width > gpui::px(0.));
        assert!(v.drawn.borrow().paint.as_ref().unwrap().marked.is_none());
        assert!(v
            .drawn
            .borrow()
            .paint
            .as_ref()
            .unwrap()
            .text
            .chars()
            .all(|c| c == '\u{2022}'));
    });
    view.update_in(&mut cx, |v, w, cx| {
        v.replace_text_in_range(None, "zz", w, cx)
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("ab");
    assert!(view.read_with(&cx, |v, _| v
        .host
        .card
        .as_ref()
        .unwrap()
        .field
        .text
        .expose()
        == b"ab"));
    cx.simulate_keystrokes("tab");
    view.update_in(&mut cx, |v, w, cx| {
        v.replace_text_in_range(None, "late", w, cx);
        assert!(v.selected_text_range(false, w, cx).is_none());
        assert_eq!(v.host.card.as_ref().unwrap().field.dots(), 2);
        v.close(cx);
        v.replace_and_mark_text_in_range(None, "late", None, w, cx);
        assert!(v.selected_text_range(false, w, cx).is_none());
    });
    assert_eq!(probe.0.get(), 0);
}

#[gpui::test]
fn luks_unlock_clipboard_preserves_password_when_paste_is_empty(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| {
        UnlockView::new(
            Arc::new(crate::test_catalogs::english()),
            Rc::new(Record::default()),
            cx,
        )
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut cx, |view, window, cx| {
        view.open_for("/dev/test", "Test", 1024, "LUKS", window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        gpui::ClipboardItem::new_string("un\u{85} lock\r\nignored".into()),
    );
    cx.simulate_keystrokes("super-v ctrl-a");
    for text in ["", "\u{85}", "\nfoo"] {
        cx.platform().write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_string(text.into()),
        );
        cx.simulate_keystrokes("super-v");
        view.read_with(&cx, |view, _| {
            let field = &view.host.card.as_ref().unwrap().field;
            assert_eq!(field.text.expose(), b"un lock");
            assert_eq!(field.entry.ime_selection().range, 0..7);
        });
    }
}
