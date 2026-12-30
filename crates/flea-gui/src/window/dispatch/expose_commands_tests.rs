//! End-to-end GPUI dispatch and eligibility guards for issue #870 exposed commands.
use super::super::{
    menus_tests::{answer, entry, home, reply, settle},
    test_shell::{land, open_root, sent, set_cursor, status},
};
use crate::{
    backend::Event as BackendEvent,
    window::{dispatch::Order, input::ActionEvent, u07_tests::read, user_keys::test_fixture},
};
use flea::{
    keys::{user, Context as Keys},
    protocol::RowFacts,
};
use gpui::Platform as _;
use gpui::{Entity, TestAppContext, VisualTestContext};

const DIR: u32 = 0o040755;
const FILE: u32 = 0o100644;

fn bind(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, toml: &str) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            test_fixture::seed(shell, cx);
            shell.user_keys.facts.keys = user::parse(toml);
            shell.user_keys_changed(window, cx);
        });
    });
}

fn dispatch_action(
    shell: &Entity<crate::state::Shell>,
    cx: &mut VisualTestContext,
    action: &'static str,
) -> bool {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.dispatch_claimed(
                Order::Action(ActionEvent::bare(action, Keys::Listing)),
                window,
                cx,
            )
        })
    })
}

#[gpui::test]
fn extract_bound_key_runs_only_on_supported_archives_and_refuses_plain_files_and_iso(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    let rows: Vec<RowFacts> = vec![
        entry("notes.txt", FILE),
        entry("disk.iso", FILE),
        entry("bundle.tar.gz", FILE),
    ];
    land(&shell, &mut cx, "/files", rows, 1);
    reply(
        &shell,
        &mut cx,
        r#"{"t":"formats","archive":["zip","tar","7z"],"extract":{"archive":true,"sevenZip":true,"zip":true}}"#,
    );
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"E\"\naction = \"extract\"\n",
    );

    // 1. Plain text file: waits for snapshot, then refuses cleanly without sending extract.
    set_cursor(&shell, &mut cx, 0);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-e");
    answer(&shell, &mut cx, &[FILE]);
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    let lines = sent();
    assert!(
        !lines.iter().any(|l| l.contains(r#""op":"extract""#)),
        "extract must refuse plain text files: {lines:?}"
    );
    assert!(!status(&shell, &mut cx).is_empty());

    // 2. ISO disk image: waits for snapshot, then refuses cleanly without sending extract.
    set_cursor(&shell, &mut cx, 1);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-e");
    answer(&shell, &mut cx, &[FILE]);
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    let lines = sent();
    assert!(
        !lines.iter().any(|l| l.contains(r#""op":"extract""#)),
        "extract must refuse .iso disk images: {lines:?}"
    );

    // 3. Supported archive: captures snapshot, validates and sends extract request.
    set_cursor(&shell, &mut cx, 2);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-e");
    answer(&shell, &mut cx, &[FILE]);
    let id = shell.read_with(&cx, |s, _| {
        s.menu.captured.as_ref().map(|c| c.id).unwrap_or(0)
    });
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"extract","paths":["/files/bundle.tar.gz"]}}"#
        ),
    );
    let lines = sent();
    assert!(
        lines.iter().any(|l| l.contains(r#""op":"extract""#)),
        "expected extract request for bundle.tar.gz: lines={lines:?}"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn copy_as_direct_keys_and_clear_selection_and_sort_and_filter_pin_work_with_guards(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2); // notes.txt

    // Direct Copy As keys copy formatted values to the clipboard.
    for (action, expected) in [
        ("copyName", "notes.txt"),
        ("copyStem", "notes"),
        ("copyRelative", "notes.txt"),
        ("copyUri", "file:///files/notes.txt"),
        ("copyQuoted", "'/files/notes.txt'"),
    ] {
        let _ = sent();
        assert!(dispatch_action(&shell, &mut cx, action), "{action}");
        let lines = sent();
        assert!(
            lines.iter().any(|l| l.contains(r#""c":"paths""#)),
            "{action} should resolve target rows: {lines:?}"
        );
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(
                    0,
                    BackendEvent::Paths(vec!["/files/notes.txt".to_owned()]),
                    window,
                    cx,
                )
            })
        });
        cx.run_until_parked();
        let clip = cx
            .platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text());
        assert_eq!(clip.as_deref(), Some(expected), "clipboard for {action}");
    }

    // clearSelection empties selected rows.
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.input_action("selectAll", window, cx);
        });
    });
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.len()),
        4
    );
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.input_action("clearSelection", window, cx));
        });
    });
    assert!(shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().selected.is_empty()));

    // Direct sort actions request the matching sort column.
    for (action, col) in [
        ("sortName", "name"),
        ("sortSize", "size"),
        ("sortModified", "mtime"),
        ("sortCreated", "btime"),
        ("sortKind", "kind"),
    ] {
        let _ = sent();
        assert!(dispatch_action(&shell, &mut cx, action), "{action}");
        let lines = sent();
        assert!(
            lines
                .iter()
                .any(|l| l.contains(&format!(r#""by":"{col}""#))),
            "{action} should sort by {col}: {lines:?}"
        );
    }
    assert!(dispatch_action(&shell, &mut cx, "sortDefault"));
    land(&shell, &mut cx, "/files", home(), 2);

    // toggleFilterPin refuses when no filter is active, and toggles pin when one stands.
    assert!(
        !dispatch_action(&shell, &mut cx, "toggleFilterPin"),
        "toggleFilterPin must refuse when no filter is active"
    );
    assert!(dispatch_action(&shell, &mut cx, "filter"));
    cx.simulate_keystrokes("n o t e");
    settle(&mut cx);
    assert!(dispatch_action(&shell, &mut cx, "toggleFilterPin"));
    assert!(shell.read_with(&cx, |s, _| s.panes[0]
        .as_ref()
        .unwrap()
        .filter
        .owner
        .pinned()));
    assert!(dispatch_action(&shell, &mut cx, "toggleFilterPin"));
    assert!(!shell.read_with(&cx, |s, _| s.panes[0]
        .as_ref()
        .unwrap()
        .filter
        .owner
        .pinned()));

    // extThumbs refuses on local storage class.
    assert!(!dispatch_action(&shell, &mut cx, "extThumbs"));

    // compare refuses on 1 file once snapshot reports one kind.
    set_cursor(&shell, &mut cx, 2);
    assert!(dispatch_action(&shell, &mut cx, "compare"));
    answer(&shell, &mut cx, &[FILE]);
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    assert_ne!(read(&shell, &mut cx, "previewKind", &[]), "compare");

    // addFavourite adds selected folder row.
    set_cursor(&shell, &mut cx, 0); // alpha dir
    assert!(dispatch_action(&shell, &mut cx, "addFavourite"));
    let favs = shell.read_with(&cx, |s, _| {
        flea::ui_logic_settings_pages::pages::at(&s.launch.settings.data, &["places", "favourites"])
            .cloned()
    });
    assert!(
        format!("{favs:?}").contains("/files/alpha"),
        "expected /files/alpha in favorites: {favs:?}"
    );

    // sort flyout opens on the Sort By submenu.
    assert!(dispatch_action(&shell, &mut cx, "sort"));
    settle(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |s, _| s
            .menu
            .menu
            .borrow()
            .flyout
            .as_ref()
            .map(|f| f.action.clone())),
        Some("sort".into())
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn move_to_and_copy_to_and_open_trash_dispatch_via_custom_bindings(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![entry("alpha", DIR), entry("notes.txt", FILE)],
        1,
    );
    set_cursor(&shell, &mut cx, 1);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"M\"\naction = \"moveTo\"\n[[ctrlshift]]\nkey = \"T\"\naction = \"openTrash\"\n",
    );

    // Bound moveTo validates and opens the Move To operation overlay.
    cx.simulate_keystrokes("ctrl-shift-m");
    answer(&shell, &mut cx, &[FILE]);
    let id = shell.read_with(&cx, |s, _| {
        s.menu.captured.as_ref().map(|c| c.id).unwrap_or(0)
    });
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"moveTo","paths":["/files/notes.txt"]}}"#
        ),
    );
    settle(&mut cx);
    assert!(
        shell.read_with(&cx, |s, cx| s
            .operation_view(0)
            .is_some_and(|v| v.read(cx).model.open())),
        "moveTo should open the Move To card"
    );

    // Close overlay, restore focus, and test bound openTrash.
    cx.simulate_keystrokes("escape");
    settle(&mut cx);
    assert!(
        !shell.read_with(&cx, |s, cx| s
            .operation_view(0)
            .is_some_and(|v| v.read(cx).model.open())),
        "escape should close the Move To card"
    );
    cx.update(|window, cx| {
        let focus = shell.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes("ctrl-shift-t");
    settle(&mut cx);
    assert!(
        shell.read_with(&cx, |s, cx| s.trash_opened(cx)),
        "openTrash should open the Trash view"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn hidden_sort_opens_flyout_and_sorts(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    shell.update(&mut cx, |s, _| {
        s.launch.settings.data = flea::jsondoc::parse(r#"{"menu":{"hidden":["sort"]}}"#).unwrap();
    });
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 0);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"S\"\naction = \"sort\"\n",
    );

    cx.simulate_keystrokes("ctrl-shift-s");
    settle(&mut cx);
    assert!(
        shell.read_with(&cx, |s, _| s.menu_opened()),
        "bound sort must open even when sort is in menu.hidden"
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| {
            s.menu
                .menu
                .borrow()
                .flyout
                .as_ref()
                .map(|f| f.action.clone())
        }),
        Some("sort".into()),
        "hidden sort shortcut must open the Sort By flyout"
    );

    let _ = sent();
    cx.simulate_keystrokes("down enter");
    settle(&mut cx);
    let lines = sent();
    assert!(
        lines.iter().any(|l| l.contains(r#""c":"sort""#)),
        "choosing a leaf in hidden sort flyout must send a sort request: {lines:?}"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}
