//! Issue 329 integration tests: fuzzy jump bar, non-filtering multi-selection, Enter/Esc/n/N, pinned-filter order, and folder clear.
use crate::{
    backend::Backend,
    g2::listing_filter::present::StripKind,
    state::{tests::shell_with, Shell},
    window::root::Root,
};
use gpui::{
    AppContext, Context, KeyDownEvent, Keystroke, Modifiers, TestAppContext, Window, WindowHandle,
};

pub(super) type Handle = WindowHandle<Root>;

pub(super) fn open(cx: &mut TestAppContext) -> (Handle, impl FnMut() -> Option<String> + use<>) {
    let (backend, read) = Backend::test_lines();
    let handle = cx.add_window(|window, cx| Root {
        shell: cx.new(|cx| {
            let shell = shell_with(backend, cx);
            window.focus(&shell.focus, cx);
            shell
        }),
    });
    (handle, read)
}

pub(super) fn edit<R>(
    cx: &mut TestAppContext,
    handle: Handle,
    f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
) -> R {
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| f(shell, window, cx))
        })
        .unwrap()
}

pub(super) fn frame(cx: &mut TestAppContext, handle: Handle) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

pub(super) fn press(
    cx: &mut TestAppContext,
    handle: Handle,
    key: &str,
    text: Option<&str>,
    control: bool,
    shift: bool,
) {
    edit(cx, handle, |shell, window, cx| {
        let keystroke = Keystroke {
            key: key.into(),
            key_char: text.map(Into::into),
            modifiers: Modifiers {
                control,
                shift,
                ..Default::default()
            },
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
        )
    });
}

pub(super) fn reply(cx: &mut TestAppContext, handle: Handle, line: &str) {
    edit(cx, handle, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(line), window, cx)
    });
}

#[gpui::test]
fn fuzzy_jump_keeps_all_rows_and_multiselection_and_cycles_with_n_and_shift_n(
    cx: &mut TestAppContext,
) {
    let (handle, mut read) = open(cx);
    frame(cx, handle);
    while read().is_some() {}

    let (listing, total) = edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.selected.clear();
        host.selected.extend([1, 4]);
        host.input.selection.sync(&host.selected);
        (host.pane.held.listing, host.pane.held.total)
    });
    assert!(total >= 100);

    // Open jump strip via `;` and type `ab`.
    press(cx, handle, ";", Some(";"), false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.jump.owner.typing());
        assert_eq!(host.jump.strip.borrow().text.kind, StripKind::Jump);
        assert!(shell.slots.strips[0].is_some());
    });
    press(cx, handle, "a", Some("a"), false, false);
    press(cx, handle, "b", Some("b"), false, false);
    let sent: Vec<String> = std::iter::from_fn(&mut read).collect();
    assert!(
        sent.iter()
            .any(|l| l.contains(r#""c":"fuzzyjump""#) && l.contains(r#""query":"ab""#)),
        "expected fuzzyjump request, got {sent:?}"
    );

    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":2,"query":"ab","n":{total},"rows":[0,2,3],"best":1,"listing":{listing},"ms":0.2}}"#
        ),
    );
    frame(cx, handle);

    // All rows remain visible, multi-selection is preserved, cursor jumped to best match row 2 ("2 / 3").
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.filter.shown.is_none());
        assert_eq!(host.pane.held.total, total);
        assert_eq!(host.pane.cursor, 2);
        assert_eq!(host.selected.as_slice(), &[1, 4]);
        assert_eq!(host.jump.strip.borrow().text.summary.as_ref(), "2 / 3");
        // Rule #1: visible drawn rows remain strictly viewport-scoped.
        assert!(host.list.borrow().visible().len() < total);
    });

    // Enter commits jump strip without opening the file, keeping highlights for n/N cycling.
    while read().is_some() {}
    press(cx, handle, "enter", None, false, false);
    assert!(read().is_none(), "Enter on jump strip must not open row");
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.jump.owner.typing());
        assert!(host.jump.owner.standing());
        assert_eq!(host.highlight_query(), "ab");
        assert_eq!(host.selected.as_slice(), &[1, 4]);
    });

    // Cycle with n / N while keeping multi-selection untouched.
    press(cx, handle, "n", Some("n"), false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 3);
        assert_eq!(host.selected.as_slice(), &[1, 4]);
        assert_eq!(host.jump.strip.borrow().text.summary.as_ref(), "3 / 3");
    });
    press(cx, handle, "n", Some("n"), false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 0);
        assert_eq!(host.jump.strip.borrow().text.summary.as_ref(), "1 / 3");
    });
    press(cx, handle, "n", Some("N"), false, true);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 3);
        assert_eq!(host.selected.as_slice(), &[1, 4]);
    });

    // Escape clears jump state and preserves multi-selection.
    press(cx, handle, "escape", None, false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.jump.owner.up());
        assert!(shell.slots.strips[0].is_none());
        assert_eq!(host.highlight_query(), "");
        assert_eq!(host.selected.as_slice(), &[1, 4]);
    });
}

#[gpui::test]
fn escape_clears_jump_before_pinned_filter_and_restores_pinned_strip(cx: &mut TestAppContext) {
    let (handle, mut read) = open(cx);
    frame(cx, handle);
    while read().is_some() {}

    let (listing, total) = edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (host.pane.held.listing, host.pane.held.total)
    });

    // Pin a `/` filter for "r".
    press(cx, handle, "/", Some("/"), false, false);
    press(cx, handle, "r", Some("r"), false, false);
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"filtered","id":1,"query":"r","n":{total},"rows":[0,1],"listing":{listing},"ms":0.1}}"#
        ),
    );
    press(cx, handle, "enter", None, false, true);
    edit(cx, handle, |shell, _, _| {
        assert!(shell.panes[0].as_ref().unwrap().filter.owner.pinned());
    });

    // Open fuzzy jump with Ctrl+J, jump inside the pinned filter, commit with Enter.
    press(cx, handle, "j", None, true, false);
    press(cx, handle, "b", Some("b"), false, false);
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":1,"query":"b","n":{total},"rows":[1],"best":0,"listing":{listing},"ms":0.1}}"#
        ),
    );
    press(cx, handle, "enter", None, false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.jump.owner.standing());
        assert_eq!(host.pane.cursor, 1);
        assert_eq!(host.jump.strip.borrow().text.kind, StripKind::Jump);
    });

    // Escape clears jump state ONLY, keeping pinned filter active and restoring its strip.
    press(cx, handle, "escape", None, false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.jump.owner.up());
        assert!(host.filter.owner.pinned());
        assert!(shell.slots.strips[0].is_some());
        assert_eq!(host.filter.strip.borrow().text.kind, StripKind::Filter);
    });
}

#[gpui::test]
fn folder_navigation_clears_jump_state(cx: &mut TestAppContext) {
    let (handle, mut read) = open(cx);
    frame(cx, handle);
    while read().is_some() {}

    let (listing, total, parent) = edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let parent = std::path::Path::new(&host.path)
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or("/")
            .to_owned();
        (host.pane.held.listing, host.pane.held.total, parent)
    });

    press(cx, handle, "j", None, true, false);
    press(cx, handle, "b", Some("b"), false, false);
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":1,"query":"b","n":{total},"rows":[1],"best":0,"listing":{listing},"ms":0.1}}"#
        ),
    );
    press(cx, handle, "enter", None, false, false);

    // Navigate to parent folder via `h` -> backend replies with new listing -> jump clears.
    press(cx, handle, "h", Some("h"), false, false);
    let next_listing = listing + 1;
    reply(
        cx,
        handle,
        &format!(r#"{{"t":"listed","path":"{parent}","n":1,"listing":{next_listing},"ms":1}}"#),
    );
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"rows","start":0,"listing":{next_listing},"rows":[{{"n":"gamma.txt","d":false,"s":10,"m":1,"p":33188,"i":"text-plain"}}],"ms":1}}"#
        ),
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.path, parent);
        assert!(!host.jump.owner.up());
        assert!(shell.slots.strips[0].is_none());
    });
}

#[test]
fn jump_actions_are_bound_without_conflict_and_rebindable_across_all_presets() {
    use flea::keys::{self, Context, Frontend, Input, Match};

    for action in ["jumpTo", "nextJumpMatch", "prevJumpMatch"] {
        assert!(keys::actions::builtin_ids().contains(&action), "{action}");
        assert!(
            keys::actions::available_in(action, Context::Listing),
            "{action}"
        );
    }
    for preset in ["default", "vim", "mac", "windows"] {
        assert_eq!(
            keys::lookup(
                preset,
                Context::Listing,
                Frontend::Gui,
                Input {
                    key: ";",
                    text: ";",
                    modifiers: 0
                }
            ),
            Match::Action("jumpTo"),
            "preset {preset} ;"
        );
        assert_eq!(
            keys::lookup(
                preset,
                Context::Listing,
                Frontend::Gui,
                Input {
                    key: "J",
                    text: "",
                    modifiers: keys::CONTROL
                }
            ),
            Match::Action("jumpTo"),
            "preset {preset} ctrl-j"
        );
        assert_eq!(
            keys::lookup(
                preset,
                Context::Listing,
                Frontend::Gui,
                Input {
                    key: "n",
                    text: "n",
                    modifiers: 0
                }
            ),
            Match::Action("nextJumpMatch"),
            "preset {preset} n"
        );
        assert_eq!(
            keys::lookup(
                preset,
                Context::Listing,
                Frontend::Gui,
                Input {
                    key: "N",
                    text: "N",
                    modifiers: keys::SHIFT
                }
            ),
            Match::Action("prevJumpMatch"),
            "preset {preset} N"
        );
    }
    let parsed = keys::user::parse("[[ctrlshift]]\nkey = \"J\"\naction = \"jumpTo\"\n");
    assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
}

#[gpui::test]
fn grid_enter_then_down_and_up_drops_pending_jump_move(cx: &mut TestAppContext) {
    let (handle, mut read) = open(cx);
    let (listing, total) = edit(cx, handle, |shell, window, cx| {
        shell.set_view(crate::window::startup::View::Grid, window, cx);
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.cursor = 1;
        host.input.selection.only(&mut host.selected, 1);
        (host.pane.held.listing, host.pane.held.total)
    });
    frame(cx, handle);
    while read().is_some() {}
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    press(cx, handle, "enter", None, false, false);
    let tile = |cx: &mut TestAppContext| {
        edit(cx, handle, |s, _, _| {
            s.panes[0].as_ref().unwrap().pane.cursor
        })
    };
    press(cx, handle, "down", None, false, false);
    assert_ne!(tile(cx), 1, "Grid Down must advance to a lower row");
    press(cx, handle, "up", None, false, false);
    assert_eq!(tile(cx), 1, "Grid Up must return to starting tile");
    let ans = format!(
        r#"{{"t":"fuzzyjumped","id":1,"query":"n","n":{total},"rows":[0,3,6],"best":0,"listing":{listing},"ms":0.1}}"#
    );
    reply(cx, handle, &ans);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            (host.pane.cursor, host.selected.as_slice()),
            (1, &[1][..]),
            "late jump answer must keep Grid cursor and selection on starting tile"
        );
        assert_eq!(host.jump.matches(listing).as_deref(), Some(&[0, 3, 6][..]));
    });
}
