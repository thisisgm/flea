use super::*;
use crate::{
    g2::{
        doc_preview::selection::tests::mounted::{click_count, clipboard, endpoints, file, run},
        quick_look_overlay::doc::View,
    },
    state::Shell,
    window::dispatch::test_shell,
};
use flea::protocol::RowFacts;
use gpui::{ClipboardItem, Entity, Modifiers, TestAppContext, VisualTestContext};

const ORIGINAL: &str = "Name\nfirst\nOLD\nlast\n";
const CHANGED: &str = "Name\nfirst\nNEW\nelse\n";
const NOTICE: &str = "File changed on disk; copy was not made.";

#[test]
fn csv_chunk_comparison_checks_cell_boundaries() {
    let original = ["a\tb".into(), "c".into()];
    let changed = ["a".into(), "b\tc".into()];
    let chunk = Chunk::table(&original);
    assert!(chunk_matches_cells(&chunk, &original));
    assert!(!chunk_matches_cells(&chunk, &changed));
}

fn redraw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn first_screen(path: String, cx: &mut Context<CsvView>) -> CsvView {
    let mut view = tests::table_view(true);
    view.set_path("partially-loaded.csv", cx);
    view.path = path;
    view.feed.margin = 0;
    assert_eq!(view.feed.ask().expect("first screen ask").count, 2);
    view.feed.sent(1);
    assert!(view.answered(
        r#"{"t":"code","token":1,"state":"plain","first":1,"total":4,"records":4,"firstRecord":1,"lines":[[0,"Name"],[0,"first"]]}"#,
        cx,
    ));
    view
}

#[test]
fn csv_select_all_copies_growth_below_the_loaded_window() {
    for text in [
        "Name\nfirst\nOLD\ninserted\nlast\n",
        "Name\nfirst\nOLD\nlast\nappended\n",
    ] {
        let (_file, path) = file(ORIGINAL.as_bytes());
        run(
            |_, cx| first_screen(path.clone(), cx),
            |view, cx| {
                let (start, _) = view.read_with(cx, |view, _| {
                    assert_eq!(view.feed.records, 4);
                    assert!(view.feed.table.at_record(3).is_none());
                    endpoints(&view.selection)
                });
                std::fs::write(&path, text).expect("grow CSV below the loaded window");
                cx.simulate_click(start, Modifiers::none());
                cx.simulate_keystrokes("ctrl-a ctrl-c");
                cx.run_until_parked();
                assert_eq!(clipboard(cx).as_deref(), Some(text));
                view.read_with(cx, |view, _| assert_eq!(view.copy_notice, None));
            },
        );
    }
}

#[test]
fn matching_csv_reread_does_not_supply_text_for_the_next_gesture() {
    let (_file, path) = file(ORIGINAL.as_bytes());
    run(
        |_, cx| first_screen(path.clone(), cx),
        |view, cx| {
            let (start, _) = view.read_with(cx, |view, _| {
                assert!(view.feed.table.at_record(3).is_none());
                endpoints(&view.selection)
            });
            cx.simulate_click(start, Modifiers::none());
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some(ORIGINAL));

            std::fs::write(&path, ORIGINAL.replace("OLD", "NEW")).expect("update unseen row");
            view.update(cx, |view, cx| {
                view.feed.sent(2);
                assert!(view.answered(
                    r#"{"t":"code","token":2,"state":"plain","first":3,"total":4,"records":4,"firstRecord":3,"lines":[[0,"NEW"],[0,"last"]]}"#,
                    cx,
                ));
            });
            redraw(cx);
            let at = view.read_with(cx, |view, _| {
                assert!(view.rows.iter().any(|row| {
                    row.record == 3 && row.cells.iter().any(|cell| cell.text.as_ref() == "NEW")
                }));
                view.selection
                    .spans
                    .iter()
                    .find(|span| span.chunk == 2)
                    .expect("newly visible row")
                    .bounds
                    .center()
            });
            click_count(at, 3, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("NEW"));
        },
    );
}

fn remove_middle_row(view: &mut CsvView) {
    let table = &mut view.feed.table;
    table.rows.remove(1);
    table.by_record.remove(&3);
    table.by_record.insert(4, 1);
    table.by_line.remove(&3);
    table.by_line.insert(4, 1);
}

fn footer(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, u64) {
    shell.update(cx, |shell, cx| {
        let footer = shell.footer(cx);
        let line = footer.read(cx).message_line();
        let line = line.read(cx);
        (
            line.drawn().primary.to_string(),
            line.messages().notice_serial(),
        )
    })
}

#[gpui::test]
fn csv_copy_checks_disk_and_owns_the_changed_notice(app: &mut TestAppContext) {
    let (_file, path) = file(ORIGINAL.as_bytes());
    let (shell, mut cx) = test_shell::open_root(app, "omarchy");
    test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![RowFacts {
            name: "table.csv".into(),
            icon: "text-csv".into(),
            mode: 0o100644,
            size: ORIGINAL.len() as u64,
            ..RowFacts::default()
        }],
        1,
    );
    cx.update(|window, cx| {
        shell.update(
            cx,
            |shell, cx| assert!(shell.open_quick_look(0, window, cx)),
        );
    });
    let table = shell.read_with(&cx, |shell, cx| {
        let look = shell.quick_look.as_ref().expect("open Quick Look");
        let body = &look.view.read(cx).subject().expect("CSV subject").body;
        match &body.doc().expect("CSV document").view {
            View::Table(table) => table.clone(),
            _ => panic!("expected CSV preview"),
        }
    });

    for reset in 0..5 {
        table.update(&mut cx, |view, cx| {
            view.set_text("table.csv", ORIGINAL, cx);
            view.path.clone_from(&path);
        });
        redraw(&mut cx);
        let before = footer(&shell, &mut cx);
        let (start, end) = table.read_with(&cx, |view, _| endpoints(&view.selection));
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        table.update(&mut cx, |view, _| {
            // The copy crosses a missing record beyond the complete first screen.
            view.feed.first_to = 2;
            remove_middle_row(view);
            assert!(view.first_screen());
        });
        let on_disk = match reset {
            0 => format!("{ORIGINAL}appended\n"),
            1 => "Name\nfirst\ninserted\nOLD\nlast\n".to_owned(),
            _ => CHANGED.to_owned(),
        };
        std::fs::write(&path, on_disk).expect("change CSV on disk");
        cx.update(|_, cx| {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string("sentinel".into()),
            )
        });
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();

        if reset == 0 {
            assert_eq!(clipboard(&mut cx).as_deref(), Some(ORIGINAL.trim_end()));
            assert_eq!(footer(&shell, &mut cx), before);
            table.read_with(&cx, |view, _| assert_eq!(view.copy_notice, None));
            continue;
        }

        assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
        table.read_with(&cx, |view, _| {
            assert!(!view.selection.chunks.contains_key(&2));
            assert!(!view.selection.waiting());
            assert_eq!(view.selection.text(), None);
            assert_eq!(view.copy_notice, Some(CopyNotice::Changed));
            assert_eq!(
                view.selection.range().expect("blocked selection").end.chunk,
                3
            );
        });
        let (text, serial) = footer(&shell, &mut cx);
        assert_eq!(text, NOTICE);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
        assert_eq!(footer(&shell, &mut cx), (NOTICE.into(), serial + 1));

        match reset {
            1 => cx.simulate_keystrokes("escape"),
            2 => {
                redraw(&mut cx);
                cx.simulate_click(start, Modifiers::none());
            }
            3 => table.update(&mut cx, |view, cx| view.set_path("/next.csv", cx)),
            _ => table.update(&mut cx, |view, cx| view.set_text("next.csv", "other\n", cx)),
        }
        cx.run_until_parked();
        assert!(footer(&shell, &mut cx).0.is_empty());
        table.read_with(&cx, |view, _| assert_eq!(view.copy_notice, None));
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
