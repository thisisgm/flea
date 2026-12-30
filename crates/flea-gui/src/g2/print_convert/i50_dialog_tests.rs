//! The five mounted output fields exercise the platform handler and retain numeric and operation guards.
use super::{
    host::OutputView,
    model::{Action, Card, Focus},
    tests::selected,
};
use flea::ui_logic_print_convert::{composition::Layout, output::Kind};
use gpui::Platform as _;
use gpui::{EntityInputHandler, TestAppContext};
use std::sync::Arc;

#[gpui::test]
fn i50_dialog_field_composition_matrix_output(cx: &mut TestAppContext) {
    for (action, kind, focus) in [
        (Action::Print, Kind::Pdf, Focus::Copies),
        (Action::Print, Kind::Pdf, Focus::Pages),
        (Action::Convert, Kind::Pdf, Focus::Pages),
        (Action::Combine, Kind::Image, Focus::Name),
        (Action::Combine, Kind::Image, Focus::Columns),
    ] {
        let (view, mut cx) = cx.add_window_view(|w, cx| {
            let palette =
                crate::list::Palette::inherited(&w.text_style(), crate::palette::Theme::default());
            OutputView::new(
                Arc::new(crate::test_catalogs::english()),
                crate::g2::file_ops::palette::CardPalette::from_list(&palette, 8.),
                cx,
            )
        });
        cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
        view.update_in(&mut cx,|v,w,cx| {
            assert!(v.open(action,selected(kind, if action == Action::Convert { &["a.pdf"] } else { &["a.pdf", "b.pdf"] }),w,cx));
            if let Some(Card::Print(p))=&v.model.card {
                let id=p.pending.unwrap().request;
                v.line(&format!(r#"{{"t":"printoptions","id":{id},"ok":true,"destinations":[{{"name":"Office","default":true}}],"printer":"Office","duplex":false,"twoSided":false,"color":false,"grayscale":false,"setupArgv":[]}}"#),cx);
            }
            if let Some(Card::Combine(c))=&mut v.model.card { c.settings.layout=Layout::Grid; }
            v.model.opening_focus=false;
            v.model.focus=Some(focus); v.flush(cx);
        });
        cx.run_until_parked();
        cx.update(|w, cx| {
            w.refresh();
            w.draw(cx);
        });
        // COPIES and COLUMNS are numbers: the input method stays off and only digits enter.
        let composes = !matches!(focus, Focus::Copies | Focus::Columns);
        view.update_in(&mut cx, |v, w, cx| {
            assert_eq!(v.accepts_text_input(w, cx), composes);
            let before = v.editor.entry.text.clone();
            v.replace_and_mark_text_in_range(None, "\u{1d11e}猫", Some(2..3), w, cx);
            if composes {
                assert_eq!(v.marked_text_range(w, cx), Some(0..3));
                assert_eq!(v.selected_text_range(false, w, cx).unwrap().range, 2..3);
            } else {
                assert_eq!(v.marked_text_range(w, cx), None);
                v.replace_text_in_range(None, "日", w, cx);
                assert!(!before.is_empty() && v.editor.entry.text == before);
            }
        });
        if composes {
            cx.update(|w, cx| {
                w.refresh();
                w.draw(cx);
            });
            view.update_in(&mut cx, |v, w, cx| {
                let bounds = v.editor.drawn.borrow().bounds.expect("field is painted");
                assert!(v.bounds_for_range(0..3, bounds, w, cx).unwrap().size.width > gpui::px(0.));
                assert!(v
                    .editor
                    .drawn
                    .borrow()
                    .paint
                    .as_ref()
                    .unwrap()
                    .marked
                    .is_some());
            });
            cx.simulate_keystrokes("enter");
            assert!(view.read_with(&cx, |v, _| !v.model.busy && v.model.run.is_none()));
        }
        view.update_in(&mut cx, |v, w, cx| {
            v.replace_text_in_range(None, "12", w, cx);
            assert_eq!(v.marked_text_range(w, cx), None);
        });
        assert_eq!(
            view.read_with(&cx, |v, _| v.editor.entry.text.clone()),
            "12"
        );
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("34");
        assert_eq!(
            view.read_with(&cx, |v, _| v.editor.entry.text.clone()),
            "34"
        );
        if !composes {
            cx.platform().write_clipboard(
                gpui::ClipboardKind::Standard,
                gpui::ClipboardItem::new_string("3x".into()),
            );
            cx.simulate_keystrokes("ctrl-a super-v");
            view.read_with(&cx, |view, _| {
                assert_eq!(view.editor.entry.text, "34");
                assert_eq!(view.editor.entry.selected, 0..2);
            });
        }
    }
}

#[gpui::test]
fn i50_dialog_closed_callback_refused_output(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|w, cx| {
        let p = crate::list::Palette::inherited(&w.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    view.update_in(&mut cx, |v, w, cx| {
        v.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.png"]),
            w,
            cx,
        );
        v.model.opening_focus = false;
        v.model.focus = Some(Focus::Name);
        v.flush(cx);
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx);
    });
    view.update_in(&mut cx, |v, w, cx| {
        v.model.close();
        v.flush(cx);
        v.replace_text_in_range(None, "late", w, cx);
        assert!(v.selected_text_range(false, w, cx).is_none());
        v.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.png"]),
            w,
            cx,
        );
        v.model.opening_focus = false;
        v.model.focus = Some(Focus::Name);
        v.flush(cx);
        v.replace_and_mark_text_in_range(None, "late", None, w, cx);
        assert!(v.editor.entry.marked.is_none());
        assert!(!v.editor.entry.text.contains("late"));
    });
}

#[gpui::test]
fn output_clipboard_cleans_paste_and_preserves_preedit(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let palette =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&palette, 8.),
            cx,
        )
    });
    view.update_in(&mut cx, |view, window, cx| {
        assert!(view.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.png"]),
            window,
            cx,
        ));
        view.model.opening_focus = false;
        view.model.focus = Some(Focus::Name);
        view.flush(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    let name = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            let Some(Card::Combine(card)) = &view.model.card else {
                panic!("expected the Combine card");
            };
            card.name.clone()
        })
    };
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        gpui::ClipboardItem::new_string("new\u{85} name\r\nignored".into()),
    );
    cx.simulate_keystrokes("ctrl-a super-v ctrl-a");
    assert_eq!(name(&mut cx), "new name");
    for text in ["", "\u{85}", "\nfoo"] {
        cx.platform().write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_string(text.into()),
        );
        cx.simulate_keystrokes("super-v");
        assert_eq!(name(&mut cx), "new name");
        view.read_with(&cx, |view, _| assert_eq!(view.editor.entry.selected, 0..8));
    }
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        gpui::ClipboardItem::new_string("x".repeat(4097)),
    );
    cx.simulate_keystrokes("super-v");
    assert_eq!(name(&mut cx), "new name");
    view.read_with(&cx, |view, _| assert_eq!(view.editor.entry.selected, 0..8));

    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        gpui::ClipboardItem::new_string("clipboard".into()),
    );
    view.update_in(&mut cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "draft", Some(1..3), window, cx);
    });
    assert_eq!(name(&mut cx), "draft");
    for chord in [
        "shift-insert",
        "super-v",
        "ctrl-v",
        "ctrl-a",
        "ctrl-c",
        "ctrl-x",
    ] {
        cx.simulate_keystrokes(chord);
        assert_eq!(name(&mut cx), "draft", "{chord}");
        view.read_with(&cx, |view, _| {
            let entry = &view.editor.entry;
            assert_eq!(entry.text, "draft", "{chord}");
            assert_eq!(entry.marked, Some(0..5), "{chord}");
            assert_eq!(entry.selected, 1..3, "{chord}");
        });
        assert_eq!(
            cx.platform()
                .read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("clipboard")
        );
    }
}
