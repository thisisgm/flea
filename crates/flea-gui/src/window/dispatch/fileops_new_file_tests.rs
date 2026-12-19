//! New File chosen from the folder's background menu opens its card, creates the file through v0.3.12's newfile request, and refuses in the card.
use super::{
    fileops_menu_tests::{choose, frame, id_of, opened},
    fileops_tests::reply,
    test_shell::{land, lists, row},
};
use crate::{
    backend::Backend,
    g2::file_ops::model::{CopyFocus, Dialog},
    state::Shell,
    window::{navigate::Step, u07_tests::read},
};
use flea::ui_logic_file_ops::lines;
use gpui::{point, px, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

// Every line the pane's backend is asked for, in the order it was asked.
fn asked(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> impl FnMut() -> Vec<String> + use<> {
    let (backend, mut read) = Backend::test_lines();
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().backend = Some(backend)
    });
    move || std::iter::from_fn(&mut read).collect()
}

// Right click on the folder's blank space, where the background menu opens.
fn background_menu(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let centre = read(shell, cx, "rowCentre", &["2"]);
    let mut values = centre
        .split_whitespace()
        .map(|value| value.parse::<f32>().unwrap());
    let (x, y) = (values.next().unwrap(), values.next().unwrap());
    cx.simulate_mouse_down(
        point(px(x), px(y + 200.)),
        MouseButton::Right,
        Modifiers::default(),
    );
    cx.run_until_parked();
}

// The card on the window's operations overlay, if one is open.
fn card(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Dialog> {
    shell.read_with(cx, |shell, cx| {
        shell
            .operation_view(0)
            .and_then(|view| view.read(cx).model.dialog.clone())
    })
}

// The created line the notice shows, as the operation sentences publish it.
fn notice(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |shell, cx| {
        let catalog = shell.locale.catalog.clone();
        shell.status_messages(cx, |messages, _| messages.notice_text(&catalog))
    })
}

fn open_card(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    background_menu(shell, cx);
    choose(shell, cx, "newFile");
    frame(cx);
}

#[gpui::test]
fn new_file_row_opens_its_card_with_the_name_prefilled_and_sends_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    open_card(&shell, cx);
    assert!(sent().is_empty(), "the card waits for Create");
    match card(&shell, cx) {
        Some(Dialog::NewFile {
            folder,
            name,
            focus: CopyFocus::Field,
            busy: false,
            error,
            ..
        }) => assert_eq!(
            (folder.as_str(), name.as_str(), error.as_str()),
            ("/files", "New File", "")
        ),
        other => panic!("New File opens its card: {other:?}"),
    }
    let field = flea::jsondoc::parse(&read(&shell, cx, "keyDeliveryState", &[])).unwrap();
    assert_eq!(
        field
            .get("activeFocusItem")
            .and_then(flea::jsondoc::Json::as_str),
        Some("QQuickTextInput")
    );
    cx.simulate_keystrokes("tab");
    frame(cx);
    let button = flea::jsondoc::parse(&read(&shell, cx, "keyDeliveryState", &[])).unwrap();
    assert_eq!(
        button
            .get("activeFocusItem")
            .and_then(flea::jsondoc::Json::as_str),
        Some("DialogButton")
    );
    assert!(sent().is_empty(), "focus traversal never creates a file");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn new_file_create_makes_the_file_and_selects_it_without_a_rename(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    open_card(&shell, cx);
    // The prefilled name opens whole, so the first typed text replaces it.
    cx.simulate_input("notes");
    cx.simulate_keystrokes("enter");
    let requests = sent();
    assert_eq!(requests.len(), 1, "{requests:?}");
    let id = id_of(&requests[0]);
    assert_eq!(
        requests,
        [format!(
            r#"{{"c":"newfile","op":"newFile","id":{id},"path":"/files","name":"notes"}}"#
        )]
    );
    assert!(matches!(
        card(&shell, cx),
        Some(Dialog::NewFile { busy: true, .. })
    ));
    cx.simulate_keystrokes("enter");
    assert!(sent().is_empty(), "a create already out sends nothing more");
    let before = lists(&shell, cx);
    reply(
        &shell,
        cx,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"newFile","ok":true,"path":"/files/notes"}}"#
        ),
    );
    assert!(card(&shell, cx).is_none(), "the card closes on its reply");
    let catalog = shell.read_with(cx, |shell, _| shell.locale.catalog.clone());
    assert_eq!(
        notice(&shell, cx),
        lines::made(&catalog, "default", "/files/notes")
    );
    assert_eq!(lists(&shell, cx), before + 1, "the folder is read again");
    let select = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().nav.pending_select.clone()
    });
    assert_eq!(
        select.as_deref(),
        Some("/files/notes"),
        "the new file lands under the cursor"
    );
    assert!(
        shell.read_with(cx, |shell, _| shell.operations.fileops.arrival[0].is_none()),
        "New File never arms the inline rename of a new folder"
    );
    assert!(
        shell.read_with(cx, |shell, _| shell.rename.edit.is_none()),
        "nothing opens for rename before the new file lands"
    );
    let rows = vec![row("alpha", true), row("beta", true), row("notes", false)];
    land(&shell, cx, "/files", rows, 2);
    let cursor = shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor);
    assert_eq!(cursor, 2, "the new file holds the cursor");
    assert!(shell.read_with(cx, |shell, _| shell.rename.edit.is_none()));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn new_file_escape_and_cancel_close_without_a_request(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    open_card(&shell, cx);
    cx.simulate_keystrokes("escape");
    assert!(card(&shell, cx).is_none(), "Escape closes the card");
    open_card(&shell, cx);
    // Tab moves the field to Cancel, and Enter on Cancel closes.
    cx.simulate_keystrokes("tab enter");
    assert!(card(&shell, cx).is_none(), "Cancel closes the card");
    assert!(sent().is_empty(), "closing sends no request");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// Pane.qml act: Recent is a history, so New File refuses there before any card opens.
#[gpui::test]
fn new_file_in_recent_refuses_before_any_card(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    let recent = flea::ui_logic_picker_portal::RECENT;
    let done = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.step(0, Step::Open(recent.into()), window, cx)
        })
    });
    assert_eq!(done, Ok(true));
    land(
        &shell,
        cx,
        recent,
        vec![row("alpha", true), row("beta", true), row("notes", false)],
        2,
    );
    // The walk into Recent asks the backend its own lines; only what New File asks counts here.
    let _ = sent();
    background_menu(&shell, cx);
    choose(&shell, cx, "newFile");
    frame(cx);
    assert!(
        card(&shell, cx).is_none(),
        "Recent cannot hold a new file, so no card opens"
    );
    let requests = sent();
    assert!(
        requests.is_empty(),
        "New File in Recent asks the backend nothing: {requests:?}"
    );
    assert_eq!(
        read(&shell, cx, "lastMessage", &[]),
        "Recent cannot hold a new file. Open a folder first"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// MenuActionDialog.qml:170 refuses "." and ".." with the slash sentence, so the card does too.
#[gpui::test]
fn new_file_dot_names_refuse_in_the_card_with_the_slash_sentence(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    for dot in [".", ".."] {
        open_card(&shell, cx);
        cx.simulate_input(dot);
        cx.simulate_keystrokes("enter");
        assert!(sent().is_empty(), "{dot} never reaches the backend");
        match card(&shell, cx) {
            Some(Dialog::NewFile {
                busy: false,
                name,
                error,
                ..
            }) => {
                assert_eq!(
                    (name.as_str(), error.as_str()),
                    (dot, "Enter a name without a /.")
                );
            }
            other => panic!("{dot} stays in the card: {other:?}"),
        }
        cx.simulate_keystrokes("escape");
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn new_file_refusal_keeps_the_card_open_with_its_sentence(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    open_card(&shell, cx);
    cx.simulate_keystrokes("enter");
    let requests = sent();
    assert_eq!(requests.len(), 1, "{requests:?}");
    let id = id_of(&requests[0]);
    let sentence = "Could not create /files/New File: File exists.";
    reply(
        &shell,
        cx,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"newFile","ok":false,"error":"{sentence}"}}"#
        ),
    );
    match card(&shell, cx) {
        Some(Dialog::NewFile {
            busy: false, error, ..
        }) => assert_eq!(error, sentence),
        other => panic!("a refused create keeps its card open: {other:?}"),
    }
    assert!(sent().is_empty(), "a refusal sends nothing more");
    let catalog = shell.read_with(cx, |shell, _| shell.locale.catalog.clone());
    assert_ne!(
        notice(&shell, cx),
        lines::made(&catalog, "default", "/files/New File")
    );
    cx.simulate_keystrokes("escape");
    assert!(card(&shell, cx).is_none());
    assert!(sent().is_empty(), "Escape after a refusal sends no request");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn new_file_name_with_a_slash_is_refused_in_the_card(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    let cx = &mut cx;
    let mut sent = asked(&shell, cx);
    open_card(&shell, cx);
    cx.simulate_input("a/b");
    cx.simulate_keystrokes("enter");
    assert!(
        sent().is_empty(),
        "a name with a slash never reaches the backend"
    );
    match card(&shell, cx) {
        Some(Dialog::NewFile {
            busy: false,
            name,
            error,
            ..
        }) => {
            assert_eq!(name, "a/b");
            assert_eq!(error, "Enter a name without a /.");
        }
        other => panic!("the slash refusal stays in the card: {other:?}"),
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn fileops_user_keys_new_file_replaces_add_network(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened(cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys = flea::keys::user::parse(
            "[[text]]\nkey = \"a\"\naction = \"newFile\"\nreplaces = \"addNetwork\"\n",
        );
        shell.user_keys_changed(window, cx);
        assert_eq!(
            shell.user_keys.facts.current_verdicts("default").unwrap(),
            &[flea::keys::user::Verdict::Replaces("addNetwork")]
        );
        let rows =
            flea::ui_logic_settings_pages::pages::user_key_rows(&shell.user_keys.facts, "default");
        assert_eq!(
            rows[1].items[0].label.resolve(&shell.locale.catalog),
            "New File…"
        );
    });

    let mut sent = asked(&shell, &mut cx);
    cx.simulate_keystrokes("a");
    frame(&mut cx);
    assert!(matches!(
        card(&shell, &mut cx),
        Some(Dialog::NewFile { folder, .. }) if folder == "/files"
    ));
    assert!(
        sent().is_empty(),
        "the keyboard opens the card before creation"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
