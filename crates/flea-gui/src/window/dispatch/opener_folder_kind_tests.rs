//! A single marked directory keeps directory navigation even when its name looks like an archive.
use super::{answering, launched, looking, quit, shell};
use crate::{
    backend::{Backend, Event},
    window::dispatch::test_shell::{asked, land_on, row, set_cursor},
};
use flea::{protocol::Reply, ui_logic_open_with_properties::runfile::IS_DIRECTORY};
use gpui::TestAppContext;

fn marked_archive_named_directory(cx: &mut TestAppContext, offscreen: bool) {
    let (shell, cx, _, _keep) = shell(cx);
    cx.simulate_keystrokes("f5");
    let first = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.first_count()
    });
    let (selected, total, rows) = if offscreen {
        (
            900,
            1000,
            (0..first)
                .map(|i| row(&format!("file-{i}.txt"), false))
                .collect(),
        )
    } else {
        (
            0,
            2,
            vec![row("backup.tar.zst", true), row("notes.txt", false)],
        )
    };
    land_on(&shell, cx, 0, "/files", rows, total, 2);
    assert!(shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        !host.pane.busy()
            && host.pane.held.listing == 2
            && host.pane.held.row(selected).is_none() == offscreen
    }));
    set_cursor(&shell, cx, 1);
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().selected = vec![selected]
    });
    // The real opener's directory status is the seam between file classification and navigation.
    answering(Some(IS_DIRECTORY), "");
    cx.simulate_keystrokes("enter");
    let id = shell.read_with(cx, |shell, _| shell.menu.sequence);
    for line in [
        format!(r#"{{"t":"menuaction","op":"snapshot","id":{id},"ok":true,"kinds":[16877]}}"#),
        format!(
            r#"{{"t":"menuaction","op":"validate","action":"open","id":{id},"ok":true,"paths":["/files/backup.tar.zst"]}}"#
        ),
    ] {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(0, Event::Producer(line), window, cx)
            })
        });
        cx.run_until_parked();
    }
    assert_eq!(launched(), ["/files/backup.tar.zst"], "a captured directory must reach the existing single-path opener instead of archive preview");
    assert_eq!(asked(&shell, cx), "/files/backup.tar.zst");
    assert_eq!(looking(&shell, cx), "false");
    assert!(!shell.read_with(cx, |shell, _| shell.open_selection_parked(0)));
    quit(&shell, cx);
}

#[gpui::test]
fn gh350_archive_named_marked_directory_navigates(cx: &mut TestAppContext) {
    marked_archive_named_directory(cx, false);
}

#[gpui::test]
fn gh350_offscreen_archive_named_marked_directory_navigates(cx: &mut TestAppContext) {
    marked_archive_named_directory(cx, true);
}

// Enter should behave as if the cursor row still belonged to the viewport.
fn open_unloaded_cursor(
    cx: &mut TestAppContext,
    mut target: flea::protocol::RowFacts,
    filtered: bool,
) {
    let (shell, cx, _, _keep) = shell(cx);
    cx.simulate_keystrokes("f5");
    let first = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.first_count()
    });
    let cursor = 900;
    let total = 1000;
    let listing = 2;
    land_on(
        &shell,
        cx,
        0,
        "/files",
        (0..first)
            .map(|i| row(&format!("item-{i}.txt"), false))
            .collect(),
        total,
        listing,
    );
    let (backend, mut requests) = Backend::test_window_lines();
    shell.update(cx, |shell, _| {
        let flea::jsondoc::Json::Obj(fields) = &mut shell.launch.settings.data else {
            panic!("settings must be an object");
        };
        fields.retain(|(key, _)| key != "scrollKeepsCursor");
        fields.push(("scrollKeepsCursor".into(), flea::jsondoc::Json::Bool(true)));
        shell.sync_scroll_keeps_cursor();
        let host = shell.panes[0].as_mut().unwrap();
        host.backend = Some(backend);
        host.pane.cursor = cursor;
        if filtered {
            // A high listing index near the start of the matches.
            host.filter.shown = Some(std::rc::Rc::from([3, cursor, 950]));
        }
        host.selected.clear();
        assert!(!host.pane.busy());
        assert!(host.pane.held.row(cursor).is_none());
    });

    cx.simulate_keystrokes("enter");
    assert!(launched().is_empty());
    assert_eq!(asked(&shell, cx), "/files");
    let (start, count) = std::iter::from_fn(&mut requests)
        .find_map(|line| {
            let start = flea::json::field_usize(&line, "start")?;
            let count = flea::json::field_usize(&line, "count")?;
            (line.contains(r#""c":"window""#) && start <= cursor && cursor < start + count)
                .then_some((start, count))
        })
        .expect("Enter asks for a window covering the unloaded cursor");
    assert!(count < total, "Enter must not fetch the whole listing");
    if !target.dir {
        target.icon = "image-x-generic".into();
    }
    let rows = (start..(start + count).min(total))
        .map(|index| {
            if index == cursor {
                target.clone()
            } else {
                row(&format!("item-{index}.txt"), false)
            }
        })
        .collect();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Reply(Reply::Rows {
                    start,
                    rows,
                    listing,
                }),
                window,
                cx,
            )
        })
    });
    cx.run_until_parked();

    if target.dir {
        assert_eq!(asked(&shell, cx), "/files/backup.tar.zst");
        assert!(launched().is_empty(), "a cursor folder opens in the pane");
        assert_eq!(looking(&shell, cx), "false");
    } else {
        assert!(launched().is_empty(), "the gallery resolves before launch");
        assert!(std::iter::from_fn(&mut requests).any(|line| {
            line.contains(r#""c":"paths""#)
                && flea::json::field_usize(&line, "images") == Some(cursor)
                && flea::json::field_usize(&line, "listing") == Some(listing)
        }));
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(
                    0,
                    Event::Paths(vec![
                        "/files/first.png".into(),
                        "/files/next.png".into(),
                        "/files/previous.png".into(),
                    ]),
                    window,
                    cx,
                )
            })
        });
        cx.run_until_parked();
        assert_eq!(
            launched(),
            ["/files/first.png /files/next.png /files/previous.png"]
        );
    }
    assert!(!shell.read_with(cx, |shell, _| shell.open_selection_parked(0)));
    quit(&shell, cx);
}

#[gpui::test]
fn enter_on_an_unloaded_archive_named_folder_navigates(cx: &mut TestAppContext) {
    open_unloaded_cursor(cx, row("backup.tar.zst", true), false);
}

#[gpui::test]
fn enter_on_an_unloaded_image_opens_the_ordered_gallery(cx: &mut TestAppContext) {
    open_unloaded_cursor(cx, row("first.png", false), false);
}

#[gpui::test]
fn enter_on_an_unloaded_filtered_match_fetches_and_opens_it(cx: &mut TestAppContext) {
    open_unloaded_cursor(cx, row("backup.tar.zst", true), true);
}
