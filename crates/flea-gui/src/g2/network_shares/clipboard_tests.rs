use super::{
    dialog::Focus,
    input_tests::{catalog, palette},
    view::NetworkView,
};
use gpui::{
    div, prelude::*, ClipboardItem, Context, Entity, EntityInputHandler, Render, TestAppContext,
    VisualTestContext, Window,
};
use std::{cell::Cell, rc::Rc};

struct Host {
    card: Entity<NetworkView>,
    bubbled: Rc<Cell<usize>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let bubbled = self.bubbled.clone();
        div()
            .id("network-clipboard-host")
            .size_full()
            .child(self.card.clone())
            .on_key_down(move |_, _, _| bubbled.set(bubbled.get() + 1))
    }
}

pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<NetworkView>, Rc<Cell<usize>>, VisualTestContext) {
    let (_root, catalog) = catalog();
    let bubbled = Rc::new(Cell::new(0));
    let (host, mut visual) = cx.add_window_view(|_, cx| Host {
        card: cx.new(|cx| NetworkView::new(catalog, palette(), cx)),
        bubbled: bubbled.clone(),
    });
    let card = visual.update(|_, cx| host.read(cx).card.clone());
    visual.update(|window, cx| card.update(cx, |view, cx| view.open(window, cx)));
    visual.update(|window, cx| window.draw(cx));
    (card, bubbled, visual)
}

pub(super) fn focus(visual: &mut VisualTestContext, card: &Entity<NetworkView>, field: Focus) {
    visual.update(|_, cx| {
        card.update(cx, |view, cx| {
            view.model.focus = field;
            view.load_input();
            view.changed(cx);
        })
    });
    visual.update(|window, cx| window.draw(cx));
}

fn put(visual: &mut VisualTestContext, text: &str) {
    visual.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(text.to_owned()),
        )
    });
}

fn clipboard(visual: &mut VisualTestContext) -> Option<String> {
    visual.update(|_, cx| {
        cx.read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
    })
}

#[gpui::test]
fn network_clipboard_edits_the_focused_text_field(cx: &mut TestAppContext) {
    let (card, bubbled, mut visual) = open(cx);
    for (field, value, paste) in [
        (Focus::User, "al\tice\u{85}\r\nignored", "ctrl-v"),
        (Focus::Host, "n\u{7f}as\nignored", "ctrl-shift-v"),
        (Focus::Label, "Home", "super-v"),
        (Focus::Port, "1445", "ctrl-v"),
        (Focus::Path, "/share", "ctrl-v"),
        (Focus::Domain, "WORK", "ctrl-v"),
    ] {
        focus(&mut visual, &card, field);
        put(&mut visual, value);
        visual.simulate_keystrokes("ctrl-a");
        visual.simulate_keystrokes(paste);
    }
    put(&mut visual, "invalid-port");
    focus(&mut visual, &card, Focus::Port);
    visual.simulate_keystrokes("ctrl-a ctrl-v");
    visual.update(|_, cx| {
        let form = &card.read(cx).model.form;
        assert_eq!(form.user, "alice");
        assert_eq!(form.host, "nas");
        assert_eq!(form.label, "Home");
        assert_eq!(form.port, "1445");
        assert_eq!(form.path, "/share");
        assert_eq!(form.domain, "WORK");
    });

    for (field, selected, remaining) in [(Focus::User, "ce", "ali"), (Focus::Host, "as", "n")] {
        focus(&mut visual, &card, field);
        put(&mut visual, "sentinel");
        visual.simulate_keystrokes("ctrl-c super-x");
        assert_eq!(clipboard(&mut visual).as_deref(), Some("sentinel"));
        visual.simulate_keystrokes("shift-left shift-left ctrl-c");
        assert_eq!(clipboard(&mut visual).as_deref(), Some(selected));
        visual.simulate_keystrokes("super-x");
        assert_eq!(clipboard(&mut visual).as_deref(), Some(selected));
        visual.update(|_, cx| {
            let view = card.read(cx);
            let form = &view.model.form;
            let value = if field == Focus::User {
                &form.user
            } else {
                &form.host
            };
            assert_eq!(value, remaining);
            assert!(view.input.selected.is_empty());
        });
    }
    assert_eq!(bubbled.get(), 0);
}

#[gpui::test]
fn network_clipboard_replaces_private_selection_without_exposing_it(cx: &mut TestAppContext) {
    let (card, bubbled, mut visual) = open(cx);
    focus(&mut visual, &card, Focus::Password);
    put(&mut visual, "a\u{1d11e}z");
    visual.simulate_keystrokes("ctrl-v left shift-left");
    visual.update(|_, cx| assert_eq!(card.read(cx).password_selection, 1..3));

    put(&mut visual, "s\t\u{85}\u{e9}\nignored");
    visual.simulate_keystrokes("shift-insert");
    visual.update(|window, cx| window.draw(cx));
    visual.update(|_, cx| {
        let view = card.read(cx);
        let mask = "\u{2022}".repeat(4);
        assert_eq!(view.model.password.expose(), "as\u{e9}z".as_bytes());
        assert_eq!(view.password_selection, 3..3);
        assert_eq!(view.input.display(), mask);
        assert!(view
            .drawn
            .borrow()
            .text
            .iter()
            .any(|text| &*text.source == mask.as_str()));
    });

    put(&mut visual, "sentinel");
    visual.simulate_keystrokes("super-a ctrl-c ctrl-x super-c super-x");
    visual.update(|_, cx| {
        let view = card.read(cx);
        assert_eq!(view.model.password.expose(), "as\u{e9}z".as_bytes());
        assert_eq!(view.password_selection, 0..4);
    });
    assert_eq!(clipboard(&mut visual).as_deref(), Some("sentinel"));
    assert_eq!(bubbled.get(), 0);
    visual.simulate_keystrokes("f6");
    assert_eq!(bubbled.get(), 1);
}

#[gpui::test]
fn network_clipboard_leaves_composing_and_locked_fields_alone(cx: &mut TestAppContext) {
    let (card, bubbled, mut visual) = open(cx);
    put(&mut visual, "sentinel");
    visual.update(|window, cx| {
        card.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(None, "preedit", Some(0..4), window, cx);
        })
    });
    visual.simulate_keystrokes("ctrl-a ctrl-c ctrl-x ctrl-v shift-insert");
    visual.update(|_, cx| {
        let view = card.read(cx);
        assert_eq!(view.input.text, "preedit");
        assert_eq!(view.input.marked, Some(0..7));
        assert_eq!(view.input.selected, 0..4);
    });
    assert_eq!(clipboard(&mut visual).as_deref(), Some("sentinel"));
    for (connecting, committed) in [(true, false), (false, true)] {
        visual.update(|window, cx| {
            card.update(cx, |view, cx| {
                view.unmark_text(window, cx);
                view.model.connecting = connecting;
                view.model.committed = committed;
                view.input.select_all();
            })
        });
        visual.simulate_keystrokes("ctrl-c ctrl-x ctrl-v");
        visual.update(|_, cx| assert_eq!(card.read(cx).model.form.host, "preedit"));
        assert_eq!(clipboard(&mut visual).as_deref(), Some("sentinel"));
    }
    assert_eq!(bubbled.get(), 0);
}

#[gpui::test]
fn network_empty_paste_preserves_host_and_password_selections(cx: &mut TestAppContext) {
    let (card, bubbled, mut visual) = open(cx);
    for field in [Focus::Host, Focus::Password] {
        focus(&mut visual, &card, field);
        put(&mut visual, "a b");
        visual.simulate_keystrokes("ctrl-a ctrl-shift-v");
        for (select, expected) in [("ctrl-a", 0..3), ("end shift-left", 2..3)] {
            visual.simulate_keystrokes(select);
            for text in ["", "\u{85}", "\nfoo"] {
                put(&mut visual, text);
                visual.simulate_keystrokes("ctrl-v");
                visual.update(|_, cx| {
                    let view = card.read(cx);
                    assert_eq!(view.input.ime_selection().range, expected);
                    if field == Focus::Password {
                        assert_eq!(view.model.password.expose(), b"a b");
                        assert_eq!(view.password_selection, expected);
                    } else {
                        assert_eq!(view.input.text, "a b");
                        assert_eq!(view.model.form.host, "a b");
                    }
                });
            }
        }
    }
    assert_eq!(bubbled.get(), 0);
}

#[gpui::test]
fn network_password_home_and_end_use_utf16_boundaries(cx: &mut TestAppContext) {
    let (card, bubbled, mut visual) = open(cx);
    focus(&mut visual, &card, Focus::Password);
    put(&mut visual, "a\u{1d11e}z");
    visual.simulate_keystrokes("ctrl-v");
    for (key, selection, reversed) in [
        ("home", 0..0, false),
        ("shift-end", 0..4, false),
        ("end", 4..4, false),
        ("shift-home", 0..4, true),
        ("home", 0..0, false),
    ] {
        visual.simulate_keystrokes(key);
        visual.update(|_, cx| {
            let view = card.read(cx);
            assert_eq!(view.password_selection, selection, "{key}");
            assert_eq!(view.password_reversed, reversed, "{key}");
            assert_eq!(view.model.password.expose(), "a\u{1d11e}z".as_bytes());
        });
    }
    assert_eq!(bubbled.get(), 0);
}

#[gpui::test]
fn network_password_eye_holds_only_for_space_and_remasks_on_tab(cx: &mut TestAppContext) {
    let (card, _, mut visual) = open(cx);
    focus(&mut visual, &card, Focus::Password);
    visual.simulate_keystrokes("tab");
    assert_eq!(visual.update(|_, cx| card.read(cx).model.focus), Focus::Eye);
    let space = gpui::Keystroke::parse("space").unwrap();
    let down = || gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    };
    visual.simulate_event(down());
    assert!(visual.update(|_, cx| card.read(cx).model.reveal));
    visual.simulate_event(gpui::KeyUpEvent {
        keystroke: space.clone(),
    });
    assert!(!visual.update(|_, cx| card.read(cx).model.reveal));
    visual.simulate_event(down());
    visual.simulate_keystrokes("tab");
    assert!(!visual.update(|_, cx| card.read(cx).model.reveal));
}

#[gpui::test]
fn network_enter_from_each_stop_obeys_the_opening_host_focus(cx: &mut TestAppContext) {
    use super::dialog::Effect;
    let (card, _, mut visual) = open(cx);
    assert_eq!(
        visual.update(|_, cx| card.read(cx).model.focus),
        Focus::Host
    );
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let _subscription = visual.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&card, move |_, event: &super::view::NetworkEvent, _| {
            events
                .borrow_mut()
                .push(matches!(event.0, Effect::Mount { .. }));
        })
    });
    let stops = visual.update(|_, cx| card.read(cx).model.ring());
    for stop in stops {
        visual.update(|window, cx| {
            card.update(cx, |view, cx| {
                view.model = Default::default();
                view.open(window, cx);
                view.model.form.host = "nas.local".into();
            });
        });
        focus(&mut visual, &card, stop);
        events.borrow_mut().clear();
        visual.simulate_keystrokes("enter");
        let sends = events.borrow().iter().any(|&sent| sent);
        assert_eq!(
            sends,
            matches!(
                stop,
                Focus::Label
                    | Focus::Host
                    | Focus::Port
                    | Focus::Path
                    | Focus::Domain
                    | Focus::User
                    | Focus::Password
                    | Focus::Connect
            ),
            "{stop:?}"
        );
        assert_eq!(
            visual.update(|_, cx| card.read(cx).model.opened),
            stop != Focus::Cancel
        );
    }
}

#[gpui::test]
fn network_assistive_eye_remasks_at_the_deadline_and_on_second_activation(cx: &mut TestAppContext) {
    let (card, _, mut visual) = open(cx);
    let click = |visual: &mut VisualTestContext| {
        card.update(visual, |view, cx| view.accessible_activate(Focus::Eye, cx));
    };
    let revealed =
        |visual: &mut VisualTestContext| card.read_with(visual, |view, _| view.model.reveal);
    click(&mut visual);
    assert!(revealed(&mut visual));
    click(&mut visual);
    assert!(!revealed(&mut visual));
    click(&mut visual);
    visual.run_until_parked();
    visual.advance_clock(std::time::Duration::from_secs(1));
    visual.run_until_parked();
    assert!(!revealed(&mut visual));
}

#[gpui::test]
fn accessibility_exposes_the_host_but_never_the_password(cx: &mut TestAppContext) {
    use crate::accessibility::text::tests::focused_entry;
    let (card, _, mut visual) = open(cx);
    visual.simulate_accessibility_activation();
    focus(&mut visual, &card, Focus::Host);
    visual.simulate_input("server");
    focused_entry(&mut visual, Some("server"));
    focus(&mut visual, &card, Focus::Password);
    visual.simulate_input("private-sentinel");
    focused_entry(&mut visual, None);
}
