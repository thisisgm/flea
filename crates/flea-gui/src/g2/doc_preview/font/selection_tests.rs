use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{clipboard, drag_points, run};
use gpui::{point, px};

#[test]
fn font_preview_facts_share_drag_copy_select_all_and_escape() {
    for family in ["Flea", &"Flea \u{c9}dition ".repeat(12)] {
        check_facts(family);
    }
}

fn sheet(family: &str, images: Vec<Decoded>, cx: &mut Context<FontView>) -> FontView {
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
        cx,
    );
    view.set_catalog(Arc::new(crate::test_catalogs::english()), cx);
    view.set_subject("/fixture/flea.ttf", 128, cx);
    view.set_active(true, cx);
    view.refresh(1.);
    view.decoded(
        Reply {
            id: view.page.pending,
            family: family.into(),
            style: "Regular".into(),
            glyphs: 14,
            files: vec!["sample.png".into(); 3],
            ..Default::default()
        },
        Some(images),
        cx,
    );
    view
}

fn check_facts(family: &str) {
    run(
        |_, cx| sheet(family, Vec::new(), cx),
        |view, cx| {
            let (from, to, want) = view.read_with(cx, |view, _| {
                let (_, placed) = view.placed.as_ref().expect("specimen laid out");
                let (source, run) = view.facts.as_ref().expect("facts laid out");
                assert!(source.contains(family));
                assert!(source.contains("14 glyphs"));
                if family.len() > 80 {
                    assert!(run.line().len < source.len(), "elided on screen");
                }
                let x = placed.facts.x;
                let y = placed.facts.y + run.line().ascent / 2.;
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
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    gpui::ClipboardItem::new_string("before select all".into()),
                )
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("before select all"));
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some(want.as_str()));
            cx.simulate_keystrokes("escape");
            cx.update(|_, cx| {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    gpui::ClipboardItem::new_string("cleared".into()),
                )
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("cleared"));
        },
    );
}

#[test]
fn restyle_keeps_facts_with_the_sheet_until_its_replacement_decodes() {
    run(
        |_, cx| sheet("First", Vec::new(), cx),
        |view, cx| {
            view.update(cx, |view, cx| {
                view.theme.foreground = "#eeeeee".into();
                view.refresh(1.);
                let id = view.page.pending;
                let new = Reply {
                    id,
                    family: "Second".into(),
                    files: vec!["sample.png".into(); 3],
                    ..Default::default()
                };
                view.answered(new.clone(), cx);
                assert!(!view.owns(id), "a duplicate reply cannot restart decoding");
                assert_eq!(view.page.look.as_ref().unwrap().reply.family, "First");
                assert!(view.facts_text().unwrap().contains("First"));
                view.theme.foreground = "#dddddd".into();
                view.refresh(1.);
                view.decoded(new.clone(), Some(Vec::new()), cx);
                assert_eq!(view.page.look.as_ref().unwrap().reply.family, "First");
                view.decoded(
                    Reply {
                        id: view.page.pending,
                        ..new
                    },
                    Some(Vec::new()),
                    cx,
                );
                assert_eq!(view.page.look.as_ref().unwrap().reply.family, "Second");
            });
        },
    );
}

enum Release {
    Unmount,
    Refusal,
    DecodeFailure,
}

#[test]
fn font_preview_release_drops_atlas_images() {
    check_release(Release::Unmount);
}

#[test]
fn a_failed_restyle_releases_the_previous_sheet_even_when_the_host_shows_an_error() {
    check_release(Release::Refusal);
    check_release(Release::DecodeFailure);
}

fn check_release(reason: Release) {
    use gpui::{div, size, AppContext, Entity, IntoElement, ParentElement, TestAppContext};

    struct Host(Option<Entity<FontView>>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div();
            if let Some(view) = &self.0
                && view.read(cx).refusal().is_none()
            {
                root = root.child(view.clone());
            }
            root
        }
    }

    let mut cx = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build();
    let image = Arc::new(crate::image_frame::still(image::RgbaImage::new(16, 16)));
    let image_id = image.id;
    let handle = cx.open_window(size(px(600.), px(400.)), |_, cx| {
        let view = cx.new(|cx| sheet("Flea", vec![(Arc::clone(&image), (16, 16))], cx));
        Host(Some(view))
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
        assert!(window.has_image_frame_atlas_entry(image_id, 0));
    })
    .unwrap();
    drop(image);
    handle
        .update(&mut cx, |host, _, cx| {
            if matches!(reason, Release::Unmount) {
                host.0 = None;
            } else {
                host.0.as_ref().unwrap().update(cx, |view, cx| {
                    view.theme.foreground = "#eeeeee".into();
                    view.refresh(1.);
                    let id = view.page.pending;
                    assert!(view.owns(id));
                    if matches!(reason, Release::DecodeFailure) {
                        view.decoded(
                            Reply {
                                id,
                                files: vec!["bad".into(); 3],
                                ..Default::default()
                            },
                            None,
                            cx,
                        );
                    } else {
                        view.answered(
                            Reply {
                                id,
                                err: Some("refused".into()),
                                ..Default::default()
                            },
                            cx,
                        );
                    }
                    assert!(view.refusal().is_some());
                });
            }
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
        assert!(!window.has_image_frame_atlas_entry(image_id, 0));
    })
    .unwrap();
}
