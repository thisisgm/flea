//! The mounted unlock field through real keys and pointer presses: Backspace after a refused try, and the held eye.
use super::{
    process::{Handle, Job, Outcome, Runner},
    unlock::Proc,
    view::UnlockView,
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use std::{rc::Rc, sync::Arc};

struct Quiet;
impl Runner for Quiet {
    fn start(&self, _: Job) -> Handle {
        Handle::probed().0
    }
}

const SECRET: &str = "s3cret-\u{e9}";

fn mounted(cx: &mut TestAppContext) -> (Entity<UnlockView>, VisualTestContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| {
        UnlockView::new(
            Arc::new(crate::test_catalogs::english()),
            Rc::new(Quiet),
            cx,
        )
    });
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut cx, |v, w, cx| {
        v.open_for("/dev/test", "Test", 1024, "crypto_LUKS", w, cx)
    });
    cx.run_until_parked();
    draw(&mut cx);
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx);
    });
}

fn painted(view: &Entity<UnlockView>, cx: &mut VisualTestContext) -> String {
    draw(cx);
    view.read_with(cx, |v, _| {
        v.drawn
            .borrow()
            .paint
            .as_ref()
            .map(|p| p.text.clone())
            .unwrap_or_default()
    })
}

fn reading(view: &Entity<UnlockView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| v.reading().unwrap_or_default())
}

fn dots(view: &Entity<UnlockView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |v, _| v.host.card.as_ref().unwrap().field.dots())
}

/// Types seven characters, presses Enter and answers with udisks' wrong-passphrase error.
fn refused(view: &Entity<UnlockView>, cx: &mut VisualTestContext) {
    cx.simulate_input("abcdefg");
    cx.simulate_keystrokes("enter");
    let wrong = Outcome {
        code: 1,
        stdout: String::new(),
        stderr: "GDBus.Error:org.freedesktop.UDisks2.Error.Failed: Incorrect passphrase.".into(),
    };
    view.update_in(cx, |v, _, cx| {
        v.host
            .card
            .as_mut()
            .unwrap()
            .exited(Proc::Unlock, &wrong, 5);
        v.refresh(cx);
    });
    assert_eq!(dots(view, cx), 7, "the refused try stays drawn");
    assert_eq!(painted(view, cx), "\u{2022}".repeat(7));
    assert!(reading(view, cx).contains("\"noteIsError\":true"));
}

fn eye(view: &Entity<UnlockView>, cx: &mut VisualTestContext) -> gpui::Point<gpui::Pixels> {
    view.read_with(cx, |v, _| v.probes.eye.get())
        .expect("the card paints its eye")
        .center()
}

fn press(at: gpui::Point<gpui::Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
}

fn shaped(view: &Entity<UnlockView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| v.drawn.borrow().shaped_text.to_string())
}

#[gpui::test]
fn backspace_after_a_refused_try_clears_every_held_dot(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    refused(&view, &mut cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        dots(&view, &mut cx),
        0,
        "one Backspace clears dots whose bytes went to udisks"
    );
    assert_eq!(painted(&view, &mut cx), "");
    let state = reading(&view, &mut cx);
    assert!(
        state.contains("\"noteIsError\":false") && state.contains("\"masked\":false"),
        "the erase clears the refusal as typing does: {state}"
    );
    cx.simulate_input("ab");
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        dots(&view, &mut cx),
        1,
        "then Backspace deletes one typed character"
    );
}

#[gpui::test]
fn delete_after_a_refused_try_clears_every_held_dot(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    refused(&view, &mut cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(dots(&view, &mut cx), 0);
}

#[gpui::test]
fn the_eye_over_held_dots_keeps_them_and_reveals_nothing(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    refused(&view, &mut cx);
    let at = eye(&view, &mut cx);
    press(at, &mut cx);
    assert!(
        view.read_with(&cx, |v, _| v.host.card.as_ref().unwrap().field.revealed),
        "the press reaches the eye"
    );
    assert_eq!(
        painted(&view, &mut cx),
        "\u{2022}".repeat(7),
        "the bytes went to udisks"
    );
    assert!(reading(&view, &mut cx).contains("\"revealed\":false"));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    assert_eq!(dots(&view, &mut cx), 7);
}

#[gpui::test]
fn holding_the_eye_shows_the_typed_text_until_the_release(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.simulate_input(SECRET);
    assert_eq!(
        painted(&view, &mut cx),
        "\u{2022}".repeat(SECRET.chars().count())
    );
    let at = eye(&view, &mut cx);
    press(at, &mut cx);
    assert!(reading(&view, &mut cx).contains("\"revealed\":true"));
    assert_eq!(
        painted(&view, &mut cx),
        SECRET,
        "the held eye shows what was typed"
    );
    view.read_with(&cx, |v, _| {
        let entry = &v.host.card.as_ref().unwrap().field.entry;
        assert!(
            !entry.text.contains("s3cret"),
            "the entry keeps only the mask"
        );
    });
    cx.simulate_input("x");
    assert_eq!(
        painted(&view, &mut cx),
        format!("{SECRET}x"),
        "typing under a held eye shows the new text"
    );
    assert!(shaped(&view, &mut cx).contains("s3cret"));
    // Dispatch directly because simulate_mouse_up can run a frame before it returns.
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
        assert!(
            !view.read(cx).drawn.borrow().shaped_text.contains("s3cret"),
            "the release drops the shown copy before repaint"
        );
    });
    assert!(reading(&view, &mut cx).contains("\"revealed\":false"));
    assert_eq!(
        painted(&view, &mut cx),
        "\u{2022}".repeat(SECRET.chars().count() + 1)
    );
}

#[gpui::test]
fn deactivating_the_window_releases_the_eye(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_window_active()));
    cx.simulate_input(SECRET);
    press(eye(&view, &mut cx), &mut cx);
    assert_eq!(painted(&view, &mut cx), SECRET);

    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.is_window_active()));
    assert!(reading(&view, &mut cx).contains("\"revealed\":false"));
    assert!(!shaped(&view, &mut cx).contains("s3cret"));
    assert_eq!(
        painted(&view, &mut cx),
        "\u{2022}".repeat(SECRET.chars().count())
    );
}

#[gpui::test]
fn a_release_dragged_off_the_eye_still_masks(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.simulate_input(SECRET);
    draw(&mut cx);
    let at = eye(&view, &mut cx);
    press(at, &mut cx);
    assert_eq!(painted(&view, &mut cx), SECRET);
    let away = gpui::point(gpui::px(5.), gpui::px(5.));
    cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
    assert!(reading(&view, &mut cx).contains("\"revealed\":false"));
    assert!(!painted(&view, &mut cx).contains("s3cret"));
}

#[gpui::test]
fn a_release_outside_the_window_still_masks(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.simulate_input(SECRET);
    draw(&mut cx);
    let at = eye(&view, &mut cx);
    press(at, &mut cx);
    assert_eq!(painted(&view, &mut cx), SECRET);
    let outside = gpui::point(gpui::px(1300.), gpui::px(900.));
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    assert!(reading(&view, &mut cx).contains("\"revealed\":false"));
    assert!(!painted(&view, &mut cx).contains("s3cret"));
}

#[gpui::test]
fn unlock_with_the_eye_held_keeps_no_shown_copy(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.simulate_input(SECRET);
    draw(&mut cx);
    press(eye(&view, &mut cx), &mut cx);
    assert!(reading(&view, &mut cx).contains("\"revealed\":true"));
    assert_eq!(painted(&view, &mut cx), SECRET);
    cx.simulate_keystrokes("enter");
    assert!(reading(&view, &mut cx).contains("\"phase\":\"unlocking\""));
    assert!(reading(&view, &mut cx).contains("\"revealed\":false"));
    assert!(
        !shaped(&view, &mut cx).contains("s3cret"),
        "Unlock drops the shown copy"
    );
}

#[gpui::test]
fn close_with_the_eye_held_keeps_no_shown_copy(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.simulate_input(SECRET);
    draw(&mut cx);
    press(eye(&view, &mut cx), &mut cx);
    assert_eq!(painted(&view, &mut cx), SECRET);
    cx.simulate_keystrokes("escape");
    assert!(
        view.read_with(&cx, |v, _| v.reading().is_none()),
        "esc closes the card"
    );
    assert!(
        !shaped(&view, &mut cx).contains("s3cret"),
        "Close drops the shown copy"
    );
}

#[test]
fn the_cards_own_backspace_clears_held_dots_too() {
    let mut card = super::unlock::Card::new();
    card.open_for("/dev/sdb1", "Backup", 0, "crypto_LUKS", "2");
    card.type_text("abcdefg");
    card.submit(0);
    let wrong = Outcome {
        code: 1,
        stdout: String::new(),
        stderr: "GDBus.Error:org.freedesktop.UDisks2.Error.Failed: x".into(),
    };
    card.exited(Proc::Unlock, &wrong, 5);
    assert_eq!(card.field.dots(), 7);
    card.backspace();
    assert_eq!(card.field.dots(), 0);
    assert!(card.note.is_none() && !card.unlock_available());
}

#[gpui::test]
fn unlock_leaves_composing_keys_with_no_key_char_to_the_platform(cx: &mut TestAppContext) {
    let (view, mut cx) = mounted(cx);
    cx.update(|window, cx| {
        let key = gpui::Keystroke {
            key: "a".into(),
            key_char: None,
            modifiers: Modifiers::none(),
            ..Default::default()
        };
        assert!(key.is_ime_in_progress());
        let result = window.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: key,
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        assert!(result.propagate);
    });
    assert_eq!(dots(&view, &mut cx), 0);
    cx.simulate_input("\u{e1}");
    assert_eq!(dots(&view, &mut cx), 1);
}

#[gpui::test]
fn unlock_password_eye_remasks_on_space_release_and_tab(cx: &mut TestAppContext) {
    let (view, mut visual) = mounted(cx);
    let tab = || gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("tab").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    visual.simulate_input(SECRET);
    visual.simulate_event(tab());
    assert!(reading(&view, &mut visual).contains(r#""focus":"eye""#));
    let space = gpui::Keystroke::parse("space").unwrap();
    let down = || gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    };
    visual.simulate_event(down());
    assert!(reading(&view, &mut visual).contains(r#""revealed":true"#));
    visual.simulate_event(gpui::KeyUpEvent {
        keystroke: space.clone(),
    });
    assert!(reading(&view, &mut visual).contains(r#""revealed":false"#));
    visual.simulate_event(down());
    visual.simulate_event(tab());
    assert!(reading(&view, &mut visual).contains(r#""revealed":false"#));
}
