//! Keyboard traversal, flyout choices and refusals in mounted menus.
use super::*;

#[gpui::test]
fn keyboard_open_steps_and_escape_returns_focus(cx: &mut TestAppContext) {
    let (handle, menu) = window(cx);
    with(cx, handle, |menu, env, window| {
        assert_eq!(
            menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window),
            Outcome::Redraw
        );
        assert_eq!(
            menu.card.as_ref().unwrap().cursor,
            Some(0),
            "the first row by key"
        );
        menu.act("cursorUp", None, "a", env, window);
        assert_eq!(
            menu.card.as_ref().unwrap().cursor,
            Some(0),
            "an end keeps the cursor"
        );
        menu.act("cursorDown", None, "a", env, window);
        menu.act("cursorDown", None, "a", env, window);
        let card = menu.card.as_ref().unwrap();
        assert!(
            card.entries[card.cursor.unwrap()].steppable(),
            "a step never lands on a separator or a disabled row"
        );
        assert_eq!(
            menu.act("escape", None, "a", env, window),
            Outcome::Closed,
            "Escape closes and hands focus back"
        );
        assert!(!menu.opened());
    });
    assert_eq!(read(&menu.borrow(), "contextMenuVisible", &[]), "false");
}

#[gpui::test]
fn flyout_keys_letters_and_tags(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let mut rows = listing_entries(&Context {
            row_mode: 0o100644,
            row_is_file: true,
            hidden: Vec::new(),
            clipboard_available: true,
            ..Context::default()
        });
        let tags: Vec<Entry> = (1..=7)
            .map(|n| Entry {
                tag: Some(n),
                ..Entry::leaf(format!("tag{n}"), Text::Data(format!("Tag {n}")))
            })
            .collect();
        if let Some(row) = rows.iter_mut().find(|e| e.action == "copyAs") {
            row.disabled = false;
        }
        rows.push(Entry {
            submenu: Some(tags),
            ..Entry::row("tags", Text::Key("menu.row.tags"), "tag")
        });
        menu.open(Face::File, rows.clone(), (40., 40.), WIDE, "a", env, window);
        assert_eq!(
            menu.open_submenu_for("copyAs", true, env, window),
            Outcome::Redraw
        );
        assert_eq!(
            menu.flyout.as_ref().unwrap().card.cursor,
            Some(0),
            "the flyout's first leaf by key"
        );
        assert_eq!(
            menu.act("parent", None, "a", env, window),
            Outcome::Redraw,
            "Left closes the flyout, the menu stays"
        );
        assert!(menu.opened() && menu.flyout.is_none());
        menu.open_submenu_for("copyAs", true, env, window);
        assert_eq!(
            menu.act("copyName", Some(&rows), "a", env, window),
            Outcome::Fire {
                action: "copyAs".into(),
                leaf: "copyName".into()
            }
        );
        menu.open(Face::File, rows.clone(), (40., 40.), WIDE, "a", env, window);
        assert_eq!(
            menu.act("tag3", Some(&rows), "a", env, window),
            Outcome::Fire {
                action: "tags".into(),
                leaf: "tag3".into()
            }
        );
        menu.open(Face::File, rows.clone(), (40., 40.), WIDE, "a", env, window);
        assert_eq!(
            menu.act("open", Some(&rows), "b", env, window),
            Outcome::Refused("menu.refusal.moved"),
            "a stale selection refuses"
        );
        assert!(!menu.opened(), "and closes");
    });
}

#[gpui::test]
fn lone_flyouts_and_locked_refusals(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let rows = file_rows();
        menu.open(Face::File, rows.clone(), (40., 40.), WIDE, "a", env, window);
        assert_eq!(
            menu.open_submenu_for("pasteAs", false, env, window),
            Outcome::Refused("menu.refusal.empty_clipboard")
        );
        menu.open(Face::File, rows.clone(), (40., 40.), WIDE, "a", env, window);
        assert_eq!(
            menu.open_submenu_for("pasteAs", true, env, window),
            Outcome::Redraw,
            "a hidden Paste As opens lone"
        );
        assert_eq!(menu.flyout.as_ref().unwrap().parent, None);
        assert_eq!(
            menu.act("pasteLink", None, "b", env, window),
            Outcome::Refused("menu.refusal.moved"),
            "a moved selection outranks the leaf"
        );
        let shipped: Vec<String> = [
            "delete",
            "openTerminal",
            "placeMenu",
            "runScript",
            "moveto",
            "copyto",
            "properties",
            "permissions",
            "copyAs",
            "extThumbs",
        ]
        .map(String::from)
        .to_vec();
        menu.open(
            Face::Rail,
            vec![Entry::row(
                "open",
                Text::Key("menu.row.open"),
                "folder-open",
            )],
            (10., 10.),
            WIDE,
            "",
            env,
            window,
        );
        assert_eq!(
            menu.open_locked("/locked", 0o040000, &shipped, (60., 60.), WIDE, env, window),
            Outcome::Refused(places::LOCKED_REFUSAL)
        );
        assert!(
            !menu.opened() && menu.handle.is_empty(),
            "a stale refusal closes the open rail menu and leaves no target"
        );
        let one: Vec<String> = vec!["openTerminal".into(), "permissions".into()];
        assert_eq!(
            menu.open_locked("/locked", 0o040000, &one, (60., 60.), WIDE, env, window),
            Outcome::Redraw
        );
        assert_eq!(
            (
                menu.handle.as_str(),
                menu.card.as_ref().unwrap().entries.len()
            ),
            ("/locked", 1),
            "one row draws copypath alone"
        );
        assert_eq!(
            menu.act("open", None, "", env, window),
            Outcome::Fire {
                action: "copypath".into(),
                leaf: String::new()
            }
        );
    });
}
