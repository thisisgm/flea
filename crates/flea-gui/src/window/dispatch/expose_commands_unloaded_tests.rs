//! End-to-end GPUI tests for off-window cursor replay under scrollKeepsCursor (#870).
use super::super::{
    menus_tests::{entry, home, settle},
    test_shell::{land, land_on, open_root},
};
use super::expose_commands_e2e_tests::bind;
use crate::backend::Event as BackendEvent;
use flea::protocol::Reply;
use gpui::{TestAppContext, VisualTestContext};

const DIR: u32 = 0o040755;
const FILE: u32 = 0o100644;

fn setup_unloaded_cursor(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut VisualTestContext,
    cursor: usize,
    total: usize,
) -> impl FnMut() -> Option<String> + use<> {
    land(shell, cx, "/files", home(), 1);
    cx.simulate_keystrokes("f5");
    let first = shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().pane.first_count());
    let rows = (0..first)
        .map(|i| entry(&format!("f{i}.txt"), FILE))
        .collect();
    land_on(shell, cx, 0, "/files", rows, total, 2);
    let (backend, requests) = crate::backend::Backend::test_window_lines();
    shell.update(cx, |s, _| {
        let flea::jsondoc::Json::Obj(fields) = &mut s.launch.settings.data else {
            panic!("settings object");
        };
        fields.retain(|(k, _)| k != "scrollKeepsCursor");
        fields.push(("scrollKeepsCursor".into(), flea::jsondoc::Json::Bool(true)));
        s.sync_scroll_keeps_cursor();
        let host = s.panes[0].as_mut().unwrap();
        host.backend = Some(backend);
        host.pane.cursor = cursor;
        assert!(host.pane.held.row(cursor).is_none());
    });
    requests
}

fn favourite_paths(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    shell.read_with(cx, |s, _| {
        flea::ui_logic_settings_pages::pages::at(&s.launch.settings.data, &["places", "favourites"])
            .and_then(flea::jsondoc::Json::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("path").and_then(flea::jsondoc::Json::as_str))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[gpui::test]
fn unloaded_cursor_waits_headlessly_without_popping_context_menu(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let (cursor, total) = (900, 1000);
    let mut requests = setup_unloaded_cursor(&shell, &mut cx, cursor, total);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"M\"\naction = \"moveTo\"\n",
    );

    cx.simulate_keystrokes("ctrl-shift-m");
    assert!(!shell.read_with(&cx, |s, _| s.menu_opened()));
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    let (start, count) = std::iter::from_fn(&mut requests)
        .find_map(|line| {
            let start = flea::json::field_usize(&line, "start")?;
            let count = flea::json::field_usize(&line, "count")?;
            (line.contains(r#""c":"window""#) && start <= cursor && cursor < start + count)
                .then_some((start, count))
        })
        .expect("window request covering unloaded cursor");

    // When the requested cursor window arrives, moveTo replays headlessly without popping the context menu.
    shell.update_in(&mut cx, |s, window, cx| {
        let listing = s.panes[0].as_ref().unwrap().pane.held.listing;
        let rows = (start..(start + count).min(total))
            .map(|i| entry(&format!("f{i}.txt"), FILE))
            .collect();
        s.receive(
            0,
            BackendEvent::Reply(Reply::Rows {
                start,
                rows,
                listing,
            }),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        !shell.read_with(&cx, |s, _| s.menu_opened()),
        "replayed unloaded cursor action must never pop the visible context menu"
    );
    assert_eq!(
        shell.read_with(&cx, |s, _| {
            s.menu.pending.as_ref().map(|(a, _)| a.clone())
        }),
        Some("moveTo".into())
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn unloaded_cursor_add_favourite_waits_and_saves_target_folder(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let (cursor, total) = (900, 1000);
    let mut requests = setup_unloaded_cursor(&shell, &mut cx, cursor, total);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"F\"\naction = \"addFavourite\"\n",
    );

    cx.simulate_keystrokes("ctrl-shift-f");
    settle(&mut cx);
    assert!(
        favourite_paths(&shell, &mut cx).is_empty(),
        "off-window target row must wait instead of saving parent /files"
    );
    let (start, count) = std::iter::from_fn(&mut requests)
        .find_map(|line| {
            let start = flea::json::field_usize(&line, "start")?;
            let count = flea::json::field_usize(&line, "count")?;
            (line.contains(r#""c":"window""#) && start <= cursor && cursor < start + count)
                .then_some((start, count))
        })
        .expect("window request covering unloaded folder cursor");

    shell.update_in(&mut cx, |s, window, cx| {
        let listing = s.panes[0].as_ref().unwrap().pane.held.listing;
        let rows = (start..(start + count).min(total))
            .map(|i| {
                if i == cursor {
                    entry("target_dir", DIR)
                } else {
                    entry(&format!("f{i}.txt"), FILE)
                }
            })
            .collect();
        s.receive(
            0,
            BackendEvent::Reply(Reply::Rows {
                start,
                rows,
                listing,
            }),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        favourite_paths(&shell, &mut cx),
        vec!["/files/target_dir".to_owned()],
        "replayed addFavourite must save the off-window target folder, never parent /files"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}
