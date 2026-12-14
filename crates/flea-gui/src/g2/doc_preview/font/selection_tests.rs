use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{clipboard, drag_points, run};

#[test]
fn font_preview_facts_share_drag_copy_select_all_and_escape() {
    let name = "/fixture/flea.ttf";
    run(
        |_, cx| {
            let mut view = FontView::new(
                Theme {
                    foreground: "#fafafa".into(),
                    surface: "#111111".into(),
                    muted: Hsla::default(),
                    size_ratio: 1.,
                },
                Metrics {
                    font: gpui::font("monospace"),
                    caption: px(12.),
                },
                crate::row::marks::Mark::File.svg(),
            );
            view.set_catalog(Arc::new(crate::test_catalogs::english()), cx);
            view.set_subject(name, 128, cx);
            view.page.look = Some(font::Look {
                path: name.into(),
                reply: Reply {
                    id: 1,
                    err: None,
                    family: "Flea".into(),
                    style: "Regular".into(),
                    glyphs: 14,
                    files: Vec::new(),
                },
            });
            view.shown = Some(Samples {
                path: name.into(),
                images: Vec::new(),
            });
            view
        },
        |view, cx| {
            let (from, to, want) = view.read_with(cx, |view, _| {
                let (_, placed) = view.placed.as_ref().expect("specimen laid out");
                let (_, run) = view.facts.as_ref().expect("facts laid out");
                let x = px(font::SIDE as f32);
                let y = px(placed.1) + run.line().ascent / 2.;
                (
                    point(x, y),
                    point(x + run.line().width + px(1.), y),
                    view.facts_text().expect("facts drawn").to_owned(),
                )
            });
            drag_points(from, to, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some(want.as_str()));
            cx.simulate_click(from, gpui::Modifiers::none());
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("before select all".into()))
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("before select all"));
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some(want.as_str()));
            cx.simulate_keystrokes("escape");
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("cleared".into()))
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("cleared"));
        },
    );
}
