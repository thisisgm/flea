use super::*;
use crate::{
    backend::Event,
    g2::context_menus::menu::Flyout,
    window::dispatch::test_shell::{land, open_root},
};
use flea::protocol::RowFacts;

#[gpui::test]
fn context_menu_accessibility_refuses_stale_disabled_and_occluded_choices(
    cx: &mut gpui::TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![RowFacts {
            name: "child".into(),
            dir: true,
            ..RowFacts::default()
        }],
        1,
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            open_folder_menu(shell, window, cx);
            let mut choice = {
                let menu = shell.menu.menu.borrow();
                let card = menu.card.as_ref().expect("file menu");
                let (index, entry) = card
                    .entries
                    .iter()
                    .enumerate()
                    .find(|(_, entry)| entry.id == "open")
                    .expect("Open item");
                Choice {
                    part: Part::Card,
                    card: card.access_id,
                    index,
                    id: entry.id.clone(),
                    action: entry.action.clone(),
                    label: card.built.lines[index].label.as_ref().unwrap().text.clone(),
                }
            };
            assert!(choice.point(&shell.menu.menu.borrow()).is_some());

            shell.retire_menu(window, cx);
            shell.menu_a11y_click(&choice, window, cx);
            assert!(!shell.menu_opened());
            assert_eq!(place(shell), "/files");

            open_folder_menu(shell, window, cx);
            assert!(choice.point(&shell.menu.menu.borrow()).is_none());
            shell.menu_a11y_click(&choice, window, cx);
            assert!(shell.menu_opened());
            assert_eq!(place(shell), "/files");

            {
                let mut menu = shell.menu.menu.borrow_mut();
                let card = menu.card.as_mut().unwrap();
                assert_ne!(choice.card, card.access_id);
                choice.card = card.access_id;
                assert!(choice.point(&menu).is_some());
                menu.card.as_mut().unwrap().entries[choice.index].disabled = true;
                assert!(choice.point(&menu).is_none());
            }
            shell.menu_a11y_click(&choice, window, cx);
            assert!(shell.menu_opened());
            assert_eq!(place(shell), "/files");

            {
                let mut menu = shell.menu.menu.borrow_mut();
                menu.card.as_mut().unwrap().entries[choice.index].disabled = false;
                assert!(choice.point(&menu).is_some());
            }
            let old_card = shell.menu.menu.borrow_mut().card.take().unwrap();
            open_folder_menu(shell, window, cx);
            {
                let mut menu = shell.menu.menu.borrow_mut();
                choice.card = menu.card.as_ref().unwrap().access_id;
                menu.flyout = Some(Flyout {
                    preview: false,
                    parent: None,
                    action: "copyAs".into(),
                    card: old_card,
                });
                assert!(choice.point(&menu).is_none());
            }
            shell.menu_a11y_click(&choice, window, cx);
            assert!(shell.menu_opened());
            assert_eq!(place(shell), "/files");

            shell.menu.menu.borrow_mut().flyout = None;
            shell.menu_a11y_click(&choice, window, cx);
            assert!(!shell.menu_opened());
            assert!(shell.menu.activating, "Open reached backend validation");
            let id = shell.menu.captured.as_ref().expect("live menu capture").id;
            let response = format!(
                r#"{{"t":"menuaction","id":{id},"op":"validate","ok":true,"action":"open","paths":["/files/child"]}}"#
            );
            shell.receive(0, Event::Producer(response), window, cx);
        })
    });
    assert_eq!(
        shell.read_with(&cx, |shell, _| place(shell).to_owned()),
        "/files/child"
    );
}

fn place(shell: &Shell) -> &str {
    shell.panes[0].as_ref().unwrap().pane.place()
}

fn open_folder_menu(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_menu(0, Some(0), (40., 100.), window, cx);
    let id = shell
        .menu
        .captured
        .as_ref()
        .expect("menu snapshot request")
        .id;
    let responses = [
        format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[16384]}}"#),
        format!(
            r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[]}}"#
        ),
    ];
    for response in responses {
        shell.receive(0, Event::Producer(response), window, cx);
    }
    assert!(shell.menu_opened());
    assert!(shell.menu.presentation.at.is_none());
}

#[test]
fn menu_items_expose_tag_check_and_submenu_states() {
    use flea::ui_logic_context_menus::entry::Entry;
    use flea::ui_logic_rail_places::tags::State;

    let applied = Entry {
        tag_state: Some(State::Applied),
        ..Default::default()
    };
    assert_eq!(
        item_node(&applied, "Red", false).toggled(),
        Some(Toggled::True)
    );

    let mixed = Entry {
        tag_state: Some(State::Mixed),
        ..Default::default()
    };
    assert_eq!(
        item_node(&mixed, "Red", false).toggled(),
        Some(Toggled::Mixed)
    );

    let absent = Entry {
        tag_state: Some(State::Absent),
        ..Default::default()
    };
    assert_eq!(
        item_node(&absent, "Red", false).toggled(),
        Some(Toggled::False)
    );

    let checked = Entry {
        check: Some(true),
        ..Default::default()
    };
    assert_eq!(
        item_node(&checked, "Name", false).toggled(),
        Some(Toggled::True)
    );

    let sub = Entry {
        submenu: Some(Vec::new()),
        ..Default::default()
    };
    let closed = item_node(&sub, "Sort By", false);
    assert_eq!(closed.has_popup(), Some(HasPopup::Menu));
    assert_eq!(closed.is_expanded(), Some(false));
    let open = item_node(&sub, "Sort By", true);
    assert_eq!(open.has_popup(), Some(HasPopup::Menu));
    assert_eq!(open.is_expanded(), Some(true));
}
