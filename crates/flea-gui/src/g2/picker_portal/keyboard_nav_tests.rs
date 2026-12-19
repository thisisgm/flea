//! Keyboard navigation in the file picker: Right/l folder browsing, Alt+Home / ~ goHome, and Save As focus switching.
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use gpui::{KeyDownEvent, Keystroke, Modifiers, TestAppContext};

fn seed(f: &mut Fixture, path: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":3,"path":"{path}"}}"#
    )));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"},{"n":"b.txt","d":false,"s":7,"m":0,"p":33188,"i":"text-x-generic"},{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

fn press_tilde(f: &mut Fixture) {
    f.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            key: "~".into(),
            key_char: Some("~".into()),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::none()
            },
            is_keypad: false,
            us_key: Some("~".into()),
        },
        is_held: false,
        prefer_character_input: false,
    });
    f.cx.run_until_parked();
}

#[gpui::test]
fn right_and_l_open_folders_in_list_view_without_submitting_files(cx: &mut TestAppContext) {
    for preset in ["default", "vim", "yazi", "classic"] {
        for key in ["right", "l"] {
            let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
            f.cx.update(|_, cx| {
                f.picker.update(cx, |picker, _| {
                    picker.chrome.preset = preset.into();
                });
            });
            seed(&mut f, "/d");
            let checks_before = f.checks.sent().len();
            f.cx.simulate_keystrokes(key);
            f.cx.run_until_parked();
            assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
            assert_eq!(
                f.checks.sent().len(),
                checks_before,
                "{preset}/{key} on a file never submits"
            );
            assert!(!f.read(|picker| picker.answered()));

            f.cx.simulate_keystrokes("down down");
            f.cx.run_until_parked();
            f.cx.simulate_keystrokes(key);
            f.cx.run_until_parked();
            assert_eq!(
                f.read(|picker| picker.listing.location.clone()),
                "/d/sub",
                "{preset}/{key} opens the highlighted folder in List view"
            );
        }
    }
}

#[gpui::test]
fn right_opens_folder_symlink_in_list_view(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":1,"path":"/d"}"#.into()));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"linked","d":false,"s":1,"m":0,"p":41471,"i":"folder","k":0}],"kinds":["Folder link"]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));

    f.cx.simulate_keystrokes("right");
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/d/linked"
    );
}

#[gpui::test]
fn alt_home_and_tilde_go_home_in_picker_without_stealing_text_input(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    seed(&mut f, "/d/sub");
    f.cx.simulate_keystrokes("alt-home");
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/home/test"
    );

    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    seed(&mut f, "/d/sub");
    press_tilde(&mut f);
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/home/test"
    );

    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d/sub","name":"a.txt"}"#,
        None,
    );
    seed(&mut f, "/d/sub");
    let field = f.read(|picker| picker.browse.filename.clone()).unwrap();
    let focus = f.cx.update(|_, cx| field.read(cx).focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.run_until_parked();
    press_tilde(&mut f);
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/d/sub",
        "~ does not navigate while Filename is focused"
    );
    f.cx.simulate_keystrokes("alt-home");
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/home/test",
        "Alt+Home still jumps to home from Filename"
    );
}

#[gpui::test]
fn save_mode_up_down_enter_listing_and_r_or_f2_return_to_filename(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"report.txt"}"#,
        None,
    );
    seed(&mut f, "/d");
    let field = f.read(|picker| picker.browse.filename.clone()).unwrap();
    let field_focus = f.cx.update(|_, cx| field.read(cx).focus.clone());
    let list_focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&field_focus, cx));
    f.cx.run_until_parked();

    f.cx.simulate_keystrokes("up");
    f.cx.run_until_parked();
    assert!(
        f.cx.update(|window, _| list_focus.is_focused(window)),
        "Up leaves Filename for the listing"
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);

    f.cx.simulate_keystrokes("r");
    f.cx.run_until_parked();
    assert!(
        f.cx.update(|window, _| field_focus.is_focused(window)),
        "r focuses Filename in Save mode"
    );
    assert_eq!(
        f.cx.update(|_, cx| field.read(cx).entry.selected.clone()),
        0..6
    );

    f.cx.simulate_keystrokes("down");
    f.cx.run_until_parked();
    assert!(
        f.cx.update(|window, _| list_focus.is_focused(window)),
        "Down leaves Filename for the listing"
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);

    f.cx.simulate_keystrokes("f2");
    f.cx.run_until_parked();
    assert!(
        f.cx.update(|window, _| field_focus.is_focused(window)),
        "F2 focuses Filename in Save mode"
    );
    assert_eq!(
        f.cx.update(|_, cx| field.read(cx).entry.selected.clone()),
        0..6
    );
}
