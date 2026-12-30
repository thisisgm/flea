//! The toolbar's delivery, ink, press and refusal contracts, driven through the live shell.
use super::{
    input::ActionEvent,
    u07_tests::{open, press, read},
};
use crate::path::{join::NetworkPath, Answer, Peeked};
use gpui::{point, px, size, Modifiers, TestAppContext};
use std::{cell::RefCell, rc::Rc};

fn drawn(centre: &str) -> gpui::Point<gpui::Pixels> {
    let mut values = centre.split_whitespace().map(|v| v.parse::<f32>().unwrap());
    point(px(values.next().unwrap()), px(values.next().unwrap()))
}

#[gpui::test]
fn u07_each_visible_toolbar_control_delivers_the_action_its_owner_knows(cx: &mut TestAppContext) {
    let (backend, mut requests) = crate::backend::Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
    cx.simulate_resize(size(px(1100.), px(700.)));
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    let seen = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let emitted = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    cx.run_until_parked();
    let chrome = shell.read_with(&cx, |shell, _| shell.chrome.view.clone().expect("mounted"));
    let _actions = cx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(&shell, move |_, event: &ActionEvent, _| {
            seen.borrow_mut().push(event.action)
        })
    });
    let _controls = cx.update(|_, cx| {
        let emitted = emitted.clone();
        cx.subscribe(&chrome, move |_, action: &&'static str, _| {
            emitted.borrow_mut().push(*action)
        })
    });
    let back = read(&shell, &mut cx, "chromeButtonCentre", &["arrow-left"]);
    press(&mut cx, &back, 1);
    assert!(
        emitted.borrow().is_empty(),
        "a disabled Back never emits: {:?}",
        emitted.borrow()
    );
    while requests().is_some() {}
    for (name, action) in [("search", "search"), ("sliders", "settings")] {
        let centre = read(&shell, &mut cx, "chromeButtonCentre", &[name]);
        press(&mut cx, &centre, 1);
        assert_eq!(emitted.borrow().last(), Some(&action));
        if action == "settings" {
            assert!(
                shell.read_with(&cx, |shell, _| shell.settings.opened),
                "real U11 owner consumed the toolbar action"
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(!shell.read_with(&cx, |shell, _| shell.settings.opened));
        } else {
            assert!(
                shell.read_with(&cx, |shell, _| {
                    shell.panes[0].as_ref().unwrap().search.owner.typing()
                }),
                "the real search owner consumed the toolbar action"
            );
            assert_eq!(
                requests().as_deref(),
                Some(r#"{"c":"searchopen","path":"/files","folder":"/files","hidden":false}"#)
            );
            assert!(requests().is_none(), "one press opens one search session");
            assert!(
                seen.borrow().is_empty(),
                "owned search is not dispatched twice"
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(!shell.read_with(&cx, |shell, _| {
                shell.panes[0].as_ref().unwrap().search.owner.active()
            }));
        }
    }
    let centre = read(&shell, &mut cx, "chromeButtonCentre", &["grid"]);
    press(&mut cx, &centre, 1);
    // The search's Escape re-lists the folder; its answer lands so the filter owner may start.
    shell.update(&mut cx, |shell, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        let path = host.pane.place().to_owned();
        let rows = vec![flea::protocol::RowFacts::default(); 320];
        let listed = flea::protocol::Reply::Listed { path, total: 1000 };
        host.pane.receive(listed).unwrap();
        let rows = flea::protocol::Reply::Rows {
            start: 0,
            rows,
            listing: 3,
        };
        host.pane.receive(rows).unwrap();
        host.changed(&shell.locale);
        cx.notify();
    });
    for _ in 0..4 {
        cx.advance_clock(std::time::Duration::from_millis(400));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
        cx.run_until_parked();
    }
    assert!(!shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.busy()));
    let before = seen.borrow().len();
    let centre = read(&shell, &mut cx, "chromeButtonCentre", &["filter"]);
    press(&mut cx, &centre, 1);
    assert_eq!(emitted.borrow().last(), Some(&"filter"));
    let up = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().filter.owner.up()
    });
    assert!(up, "the real filter owner consumed the toolbar action");
    assert_eq!(
        seen.borrow().len(),
        before,
        "owned filter is not dispatched twice"
    );
    let centre = read(&shell, &mut cx, "chromeButtonCentre", &["sort"]);
    let sorts = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().nav.counters.sorts
    });
    press(&mut cx, &centre, 1);
    // The listing family runs sortNext, so the control's effect is the next order asked for.
    assert_eq!(
        shell.read_with(&cx, |shell, _| {
            let nav = &shell.panes[0].as_ref().unwrap().nav;
            (nav.sort_mark(), nav.counters.sorts)
        }),
        ("size:desc".to_owned(), sorts + 1),
        "the sort control must deliver the action keys.toml names"
    );
    let up = read(&shell, &mut cx, "chromeButtonCentre", &["arrow-up"]);
    press(&mut cx, &up, 1);
    assert_eq!(emitted.borrow().last(), Some(&"up"), "an enabled Up emits");
    assert_eq!(
        shell
            .read_with(&cx, |shell, _| {
                shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .pane
                    .swap
                    .pending
                    .as_ref()
                    .map(|pending| pending.path.clone())
            })
            .as_deref(),
        Some("/"),
        "Up reaches the real navigation owner"
    );
}

#[gpui::test]
fn u07_hover_and_press_are_read_from_the_pointer(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx);
    let centre = read(&shell, &mut cx, "chromeButtonCentre", &["search"]);
    let at = drawn(&centre);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    let state =
        flea::jsondoc::parse(&read(&shell, &mut cx, "chromeButtonState", &["search"])).unwrap();
    assert_eq!(
        state.get("hovered").and_then(flea::jsondoc::Json::as_bool),
        Some(true)
    );
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: gpui::MouseButton::Left,
        click_count: 1,
        modifiers: Modifiers::none(),
        first_mouse: false,
    });
    cx.run_until_parked_with_frame();
    let chrome = shell.read_with(&cx, |shell, _| shell.chrome.view.clone().unwrap());
    assert!(chrome.read_with(&cx, |view, _| view.frame.borrow().controls[2].pressed));
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked_with_frame();
    assert!(!chrome.read_with(&cx, |view, _| view.frame.borrow().controls[2].pressed));
}

#[test]
fn u07_a_focused_live_mark_inks_in_the_foreground_like_its_ring() {
    use crate::path::mark::mark_ink;
    let theme = crate::palette::Theme::default();
    let (muted, foreground) = (theme.background, theme.foreground);
    assert_eq!(mark_ink(true, true, muted, foreground), foreground);
    assert_eq!(mark_ink(true, false, muted, foreground), muted);
    assert_eq!(mark_ink(false, true, muted, foreground), muted);
}

#[gpui::test]
fn u07_a_typed_network_address_is_refused_until_the_network_owner_subscribes(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx);
    let owner = Rc::new(RefCell::new(Vec::<(usize, String)>::new()));
    let _network = cx.update(|_, cx| {
        let owner = owner.clone();
        cx.subscribe(&shell, move |_, event: &NetworkPath, _| {
            owner.borrow_mut().push((event.side, event.uri.clone()))
        })
    });
    let status = |shell: &gpui::Entity<crate::state::Shell>, cx: &mut gpui::VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().status.to_string()
        })
    };
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("smb://host/share");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        status(&shell, &mut cx),
        crate::path::Said::NetworkUnavailable
            .text(&shell.read_with(&cx, |s, _| s.locale.catalog.clone()))
    );
    assert!(owner.borrow().is_empty());
    shell.update(&mut cx, |shell, _| shell.chrome.network = true);
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("smb://host/share");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        owner.borrow().as_slice(),
        [(0, "smb://host/share".to_owned())]
    );
}

#[gpui::test]
fn u07_a_peeked_answer_the_path_never_asked_falls_through_to_the_next_consumer(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx);
    cx.run_until_parked();
    let foreign = Answer::Peeked(Peeked {
        path: "/a".into(),
        hidden: false,
        dirs: vec!["b".into()],
        ..Default::default()
    });
    let back = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.path_answer(0, foreign.clone(), window, cx)
        })
    });
    assert_eq!(
        back,
        Some(foreign),
        "the columns join takes what the bar never asked"
    );
}

#[gpui::test]
fn u07_button_size_reads_the_drawn_box_of_a_visible_glyph(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx);
    let state =
        flea::jsondoc::parse(&read(&shell, &mut cx, "chromeButtonState", &["search"])).unwrap();
    let rect: Vec<i64> = state
        .get("rect")
        .and_then(flea::jsondoc::Json::as_str)
        .unwrap()
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let chrome = shell.read_with(&cx, |shell, _| shell.chrome.view.clone().unwrap());
    let bounds = chrome
        .read_with(&cx, |view, _| view.frame.borrow().controls[2].bounds)
        .expect("search drew");
    let expected = format!(
        "{}x{}",
        (f32::from(bounds.size.width) + 0.5).floor(),
        (f32::from(bounds.size.height) + 0.5).floor()
    );
    assert_eq!(
        read(&shell, &mut cx, "chromeButtonSize", &["search"]),
        expected
    );
    assert_eq!(rect.len(), 4);
    assert!(read(&shell, &mut cx, "chromeButtonSize", &["no-such-glyph"]).is_empty());
}

// EY-400: the mounted toolbar and its painted mark follow a real text-size change.
#[gpui::test]
fn ey400_the_toolbar_band_and_marks_follow_the_text_size(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                flea::jsondoc::parse(r#"{"display":{"textSize":{"mode":14}}}"#).unwrap(),
                window,
                cx,
            );
        })
    });
    cx.update(|window, cx| window.draw(cx));
    let chrome = shell.read_with(&cx, |shell, _| shell.chrome.view.clone().expect("mounted"));
    chrome.read_with(&cx, |view, _| {
        let frame = view.frame.borrow();
        assert_eq!(
            f32::from(frame.controls[2].bounds.unwrap().size.height),
            30.
        );
        assert_eq!(
            f32::from(frame.controls[2].mark_bounds.unwrap().size.width),
            16.
        );
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.settings_action("textSizeUp", window, cx));
            assert!(shell.settings_action("textSizeUp", window, cx));
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    chrome.read_with(&cx, |view, _| {
        let frame = view.frame.borrow();
        let button = frame.controls[2]
            .bounds
            .expect("search drew after the text-size change");
        let mark = frame.controls[2].mark_bounds.expect("search mark painted");
        assert_eq!(
            (f32::from(button.size.width), f32::from(button.size.height)),
            (24., 43.)
        );
        assert_eq!(
            (f32::from(mark.size.width), f32::from(mark.size.height)),
            (23., 23.)
        );
    });
}
