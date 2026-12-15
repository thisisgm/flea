//! Issue #678: clipboard and selection hotkeys on filtered listings across typing, pointer and standing states.
use super::{edit, frame, open, press, reply, Handle};
use crate::backend::Event as BackendEvent;
use gpui::{
    point, px, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    TestAppContext,
};

fn drain(read: &mut impl FnMut() -> Option<String>) -> Vec<String> {
    std::iter::from_fn(read).collect()
}

fn press_mods(
    cx: &mut TestAppContext,
    handle: Handle,
    key: &str,
    text: Option<&str>,
    modifiers: Modifiers,
) {
    edit(cx, handle, |shell, window, cx| {
        let keystroke = Keystroke {
            key: key.into(),
            key_char: text.map(Into::into),
            modifiers,
            ..Default::default()
        };
        shell.key(
            &KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            },
            window,
            cx,
        );
    });
}

fn setup_filtered(
    cx: &mut TestAppContext,
    rows_json: &str,
) -> (Handle, impl FnMut() -> Option<String>) {
    let (handle, mut read) = open(cx);
    frame(cx, handle);
    let _ = drain(&mut read);
    press(cx, handle, "/", Some("/"), false);
    press(cx, handle, "f", Some("f"), false);
    let _ = drain(&mut read);
    let line = format!(
        r#"{{"t":"filtered","id":1,"query":"f","n":1000,"rows":{rows_json},"close":[],"ms":0.010,"listing":2}}"#
    );
    reply(cx, handle, &line);
    frame(cx, handle);
    (handle, read)
}

#[gpui::test]
fn filtered_standing_v_selection_runs_copy_and_cut_hotkeys(cx: &mut TestAppContext) {
    let (handle, mut read) = setup_filtered(cx, "[3,5,700]");
    // Down leaves the filter line; v marks rows 5 and 700.
    press(cx, handle, "down", None, false);
    press(cx, handle, "v", Some("v"), false);
    press(cx, handle, "down", None, false);
    press(cx, handle, "v", Some("v"), false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.filter.owner.typing() && host.filter.owner.up());
        assert_eq!(host.selected, vec![5, 700]);
    });
    let _ = drain(&mut read);
    press(cx, handle, "c", None, true);
    let sent = drain(&mut read);
    assert!(
        sent.iter()
            .any(|line| line == r#"{"c":"paths","rows":[5,700]}"#),
        "Ctrl+C must ask paths for multi-selected filtered rows: {sent:?}"
    );
    edit(cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            BackendEvent::Paths(vec!["/files/row-5".into(), "/files/row-700".into()]),
            window,
            cx,
        );
    });
    let sent = drain(&mut read);
    assert!(
        sent.iter()
            .any(|line| line.contains(r#""c":"clipSet","op":"copy""#)
                && line.contains("/files/row-5")
                && line.contains("/files/row-700")),
        "Ctrl+C must publish clipSet copy: {sent:?}"
    );
    // Cut hotkey (x) on the same multi-selection.
    press(cx, handle, "x", Some("x"), false);
    let sent = drain(&mut read);
    assert!(
        sent.iter()
            .any(|line| line == r#"{"c":"paths","rows":[5,700]}"#),
        "x must ask paths for multi-selected filtered rows: {sent:?}"
    );
    edit(cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            BackendEvent::Paths(vec!["/files/row-5".into(), "/files/row-700".into()]),
            window,
            cx,
        );
    });
    let sent = drain(&mut read);
    assert!(
        sent.iter()
            .any(|line| line.contains(r#""c":"clipSet","op":"cut""#)
                && line.contains("/files/row-5")
                && line.contains("/files/row-700")),
        "x must publish clipSet cut: {sent:?}"
    );
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn clicking_filtered_list_commits_typing_so_v_and_clipboard_hotkeys_work(cx: &mut TestAppContext) {
    let (handle, mut read) = setup_filtered(cx, "[3,5,700]");
    edit(cx, handle, |shell, _, _| {
        assert!(shell.panes[0].as_ref().unwrap().filter.owner.typing());
    });
    // Click the first filtered row while the filter strip still has the typing caret.
    let at = edit(cx, handle, |shell, _, _| {
        let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
        point(
            frame.bounds.left() + px(40.),
            frame.bounds.top() + px(frame.row * 0.5),
        )
    });
    edit(cx, handle, |shell, window, cx| {
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        shell.pointer_down(0, &down, window, cx);
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        shell.pointer_up(0, &up, window, cx);
    });
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(
            !host.filter.owner.typing(),
            "clicking a row must commit filter typing"
        );
        assert!(host.filter.owner.up(), "non-empty filter stays standing");
        assert_eq!(host.filter.owner.query(), "f");
    });
    // Now v and Ctrl+X work immediately instead of typing into the filter strip.
    press(cx, handle, "v", Some("v"), false);
    press(cx, handle, "down", None, false);
    press(cx, handle, "v", Some("v"), false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.filter.owner.query(), "f");
        assert_eq!(host.selected, vec![3, 5]);
    });
    let _ = drain(&mut read);
    press(cx, handle, "x", None, true);
    let sent = drain(&mut read);
    assert!(
        sent.iter()
            .any(|line| line == r#"{"c":"paths","rows":[3,5]}"#),
        "Ctrl+X after clicking filtered row must ask paths: {sent:?}"
    );
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn typing_filter_leaves_line_on_chorded_copy_cut_and_shift_down(cx: &mut TestAppContext) {
    let (handle, mut read) = setup_filtered(cx, "[3,5,700]");
    // Plain y still types into the filter query.
    press(cx, handle, "y", Some("y"), false);
    edit(cx, handle, |shell, _, _| {
        let owner = &shell.panes[0].as_ref().unwrap().filter.owner;
        assert!(owner.typing() && owner.query() == "fy");
    });
    reply(
        cx,
        handle,
        r#"{"t":"filtered","id":2,"query":"fy","n":1000,"rows":[3,5,700],"close":[],"ms":0.010,"listing":2}"#,
    );
    // When filter text IS selected, Ctrl+C stays on the line and does not copy files.
    edit(cx, handle, |shell, _, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .entry
            .borrow_mut()
            .select_all();
    });
    let _ = drain(&mut read);
    press(cx, handle, "c", None, true);
    assert!(
        drain(&mut read).is_empty(),
        "Ctrl+C with selected filter text must not copy files"
    );
    edit(cx, handle, |shell, _, _| {
        let owner = &shell.panes[0].as_ref().unwrap().filter.owner;
        assert!(owner.typing());
        owner.entry.borrow_mut().move_to(2);
    });
    // Shift+Down leaves the filter line and extends selection on filtered rows.
    press_mods(
        cx,
        handle,
        "down",
        None,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.filter.owner.typing() && host.filter.owner.up());
        assert_eq!(host.selected, vec![3, 5]);
    });
    // Re-enter typing and press Ctrl+C with no query text selected: commits and copies [3, 5].
    press(cx, handle, "/", Some("/"), false);
    edit(cx, handle, |shell, _, _| {
        assert!(shell.panes[0].as_ref().unwrap().filter.owner.typing());
    });
    let _ = drain(&mut read);
    press(cx, handle, "c", None, true);
    let sent = drain(&mut read);
    assert!(
        sent.iter()
            .any(|line| line == r#"{"c":"paths","rows":[3,5]}"#),
        "Ctrl+C with no query text selected must commit and copy selected rows: {sent:?}"
    );
    edit(cx, handle, |shell, _, _| {
        assert!(!shell.panes[0].as_ref().unwrap().filter.owner.typing());
        shell.stop_for_app_quit();
    });
}

#[gpui::test]
fn empty_filter_refuses_copy_cut_carry_and_allows_paste(cx: &mut TestAppContext) {
    let (handle, mut read) = setup_filtered(cx, "[]");
    press(cx, handle, "down", None, false);
    let _ = drain(&mut read);
    for (key, text, ctrl) in [
        ("c", None, true),
        ("x", None, true),
        ("y", Some("y"), false),
        ("x", Some("x"), false),
        ("X", Some("X"), false),
    ] {
        press(cx, handle, key, text, ctrl);
        let sent = drain(&mut read);
        assert!(
            !sent.iter().any(|line| line.contains(r#""c":"paths""#)),
            "0-match filter must not ask paths for hidden row on {key}: {sent:?}"
        );
    }
    // Paste in a 0-match filtered folder still reaches clipGet.
    press(cx, handle, "p", Some("p"), false);
    let sent = drain(&mut read);
    assert!(
        sent.iter().any(|line| line == r#"{"c":"clipGet"}"#),
        "paste must still work in a 0-match filtered folder: {sent:?}"
    );
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
}
