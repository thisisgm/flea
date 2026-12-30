//! The rail field only attaches while its own row holds the keyboard.
use super::{draw, TestAppContext, VisualTestContext};
use crate::g2::rail_places::producer::Producer;
use flea::ui_logic_rail_places::{
    order::{Heading, RailSection},
    rail::{Group, Kind, RailEntry},
};
use gpui::{div, prelude::*, AppContext, Context, Entity, FocusHandle, Window};
use std::{path::PathBuf, sync::Arc};

struct RailFixture {
    producer: Entity<Producer>,
    focus: FocusHandle,
    other: FocusHandle,
}

impl Render for RailFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(gpui::px(192.))
                    .h_full()
                    .track_focus(&self.focus)
                    .child(self.producer.clone()),
            )
            .child(div().id("other-control").track_focus(&self.other))
    }
}

fn ready(cx: &mut TestAppContext) -> (Entity<RailFixture>, VisualTestContext) {
    let mut result = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        let other = cx.focus_handle();
        let producer = cx.new(|cx| {
            Producer::from_sections(
                Arc::new(crate::test_catalogs::english()),
                vec![RailSection {
                    heading: Heading::Plugin("Network".into()),
                    rows: vec![RailEntry {
                        group: Group::Network,
                        kind: Kind::Share,
                        label: "NAS".into(),
                        ..Default::default()
                    }],
                }],
                PathBuf::from("/unused-test-backend"),
                cx,
            )
        });
        producer.update(cx, |p, cx| {
            p.model.borrow_mut().focused = true;
            assert!(p.start_rename(0, cx));
        });
        window.focus(&focus, cx);
        RailFixture {
            producer,
            focus,
            other,
        }
    });
    draw(&mut result.1);
    result
}

#[gpui::test]
fn i50_rename_rail_handler_attachment(cx: &mut TestAppContext) {
    let (fixture, mut cx) = ready(cx);
    cx.simulate_input("倉庫");
    fixture.read_with(&cx, |f, cx| {
        let p = f.producer.read(cx);
        assert_eq!(p.rename_text(), "倉庫");
        assert!(p.laid.borrow().row(0).unwrap().editor.is_some());
    });
    cx.update(|w, _| w.remove_window());
}

#[gpui::test]
fn i50_rename_rail_blur(cx: &mut TestAppContext) {
    let (fixture, mut cx) = ready(cx);
    cx.simulate_input("draft");
    cx.update(|w, cx| {
        fixture.update(cx, |f, cx| {
            f.producer
                .update(cx, |p, _| p.model.borrow_mut().focused = false);
            w.focus(&f.other, cx);
        })
    });
    draw(&mut cx);
    cx.simulate_input("stale");
    fixture.read_with(&cx, |f, cx| {
        assert_eq!(
            f.producer.read(cx).rename_text(),
            "draft",
            "a rail that lost keyboard focus cannot attach its editor to another control"
        );
    });
    cx.update(|w, _| w.remove_window());
}

#[gpui::test]
fn i50_rename_rail_offscreen_field_has_no_handler(cx: &mut TestAppContext) {
    let (fixture, mut cx) = ready(cx);
    cx.simulate_resize(gpui::size(gpui::px(192.), gpui::px(1.)));
    draw(&mut cx);
    cx.simulate_input("hidden");
    fixture.read_with(&cx, |f, cx| {
        assert_eq!(
            f.producer.read(cx).rename_text(),
            "NAS",
            "an offscreen rail name cannot receive platform text"
        );
    });
    cx.update(|w, _| w.remove_window());
}

#[gpui::test]
fn rail_rename_accepts_platform_clipboard_shortcuts(cx: &mut TestAppContext) {
    let (fixture, mut cx) = ready(cx);
    let producer = fixture.read_with(&cx, |fixture, _| fixture.producer.clone());
    cx.update(|_, cx| {
        producer.update(cx, |producer, cx| {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                gpui::ClipboardItem::new_string("N\u{1}A\u{85}S\nignored".into()),
            );
            let mut press = |chord| {
                assert!(producer.rename_key(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(chord).unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    cx,
                ));
                producer.rename_text()
            };
            press("shift-insert");
            assert_eq!(press("ctrl-shift-v"), "NASNAS");
            press("super-a");
            press("super-c");
            press("end");
            assert_eq!(press("super-v"), "NASNASNASNAS");
            press("super-a");
            assert_eq!(press("super-x"), "");
            assert_eq!(press("super-v"), "NASNASNASNAS");
        });
    });
}

#[gpui::test]
fn i50_rename_rail_selection_uses_the_focus_plate(cx: &mut TestAppContext) {
    let (fixture, mut cx) = ready(cx);
    let theme = crate::palette::Theme::from_text(
        "background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'",
    );
    cx.update(|_, cx| cx.set_global(theme));
    draw(&mut cx);
    fixture.read_with(&cx, |fixture, cx| {
        assert!(!fixture
            .producer
            .read(cx)
            .model
            .borrow()
            .editor
            .selected
            .is_empty());
    });
    let expected = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme)
        .controls
        .focus;
    let quads = cx.update(|window, _| window.painted_quads());
    assert!(
        quads
            .iter()
            .any(|quad| quad.background.as_solid() == Some(expected)),
        "the rail selection paints the opaque focus plate"
    );
    assert!(
        !quads
            .iter()
            .any(|quad| quad.background.as_solid() == Some(expected.opacity(0.14))),
        "the rail selection no longer paints the old translucent wash"
    );
    cx.update(|window, _| window.remove_window());
}
