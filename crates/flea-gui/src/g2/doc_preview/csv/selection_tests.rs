use super::*;
use crate::g2::doc_preview::csv::{TableFace, TablePalette};
use crate::g2::doc_preview::selection::tests::mounted::{
    click_count, clipboard, drag_points, endpoints, file, run, run_inset,
};

fn table_view(look: bool) -> CsvView {
    let ink = crate::palette::Theme::default().foreground;
    CsvView::new(
        look,
        TableFace {
            font: gpui::font("monospace"),
            caption: px(12.),
            line: 16.,
            row_padding_x: 6.,
            hairline: 1.,
        },
        TablePalette {
            foreground: ink,
            bright: ink,
            muted: ink,
        },
    )
}

#[test]
fn csv_drag_copy_all_and_sheet_change_use_tsv_bytes() {
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("Sheet.tsv", "Name\tCount\nalpha\t12\nbeta\t34\n", cx);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tCount\nalpha\t12\nbeta\t34")
            );
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tCount\nalpha\t12\nbeta\t34\n")
            );
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
            drag_points(start, end, cx);
            view.update(cx, |view, cx| view.set_text("Other.tsv", "different\n", cx));
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
        },
    );
}

#[test]
fn r2_csv_copies_full_elided_ascii_and_multibyte_cells() {
    for value in ["long-cell".repeat(80), "\u{e9}\u{4e2d}".repeat(200)] {
        run(
            |_, cx| {
                let mut view = table_view(false);
                view.set_text("wide.csv", &format!("Name,Other\n{value},last\n"), cx);
                view
            },
            |view, cx| {
                let (start, end) = view.read_with(cx, |view, _| {
                    let span = view
                        .selection
                        .spans
                        .iter()
                        .find(|span| span.chunk == 1 && span.start == 0)
                        .expect("first body cell");
                    assert_eq!(span.end_byte, Some(value.len()));
                    assert!(span.len < value.len());
                    let y = span.bounds.center().y;
                    (point(span.bounds.left(), y), point(span.bounds.right(), y))
                });
                drag_points(start, end, cx);
                cx.simulate_keystrokes("ctrl-c");
                assert_eq!(clipboard(cx).as_deref(), Some(value.as_str()));
            },
        );
    }
}

#[test]
fn r2_csv_tsv_quotes_tabs_newlines_carriage_returns_and_quotes() {
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("sample.csv", "Name,Other\n\"a\tb\nc\"\"d\",end\n", cx);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tOther\n\"a\tb\nc\"\"d\"\tend\n")
            );
        },
    );
    let chunk = Chunk::table(&["a\rb".into()]);
    let mut out = String::new();
    assert_eq!(chunk.append_selected(&mut out, 0..3, true), Some(()));
    assert_eq!(out, "\"a\rb\"");
}

#[test]
fn r2_large_csv_copies_available_rows() {
    let (source, path) = file(b"Name,Other\nalpha,1\n");
    source.set_len(BYTE_GATE + 1).expect("sparse large CSV");
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("large.csv", "Name,Other\nalpha,1\n", cx);
            view.path = path.clone();
            view
        },
        |view, cx| {
            view.update(cx, |view, _| view.feed.records = 4);
            let (start, _) = view.read_with(cx, |view, _| endpoints(&view.selection));
            cx.simulate_click(start, gpui::Modifiers::none());
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("Name\tOther\nalpha\t1\n"));
            view.read_with(cx, |view, _| {
                assert!(!view.selection.contiguous);
            });
        },
    );
}

#[test]
fn r2_idle_csv_mouse_down_out_emits_no_notification() {
    run_inset(
        |_, _| table_view(true),
        |view, cx| {
            crate::g2::doc_preview::selection::tests::mounted::assert_idle_click_silent(&view, cx);
        },
    );
}

#[test]
fn r3_csv_copies_one_cell_raw_and_quotes_a_range_crossing_cells() {
    let chunk = Chunk::table(&["a\tb\"c".into(), "end".into()]);
    let mut copied = String::new();
    assert_eq!(chunk.append_selected(&mut copied, 1..4, false), Some(()));
    assert_eq!(copied, "\tb\"");
    copied.clear();
    assert_eq!(chunk.append_selected(&mut copied, 1..9, false), Some(()));
    assert_eq!(copied, "\"\tb\"\"c\"\tend");
}

#[test]
fn changed_csv_select_all_rebuilds_one_version_and_next_drag_uses_displayed_rows() {
    const OLD: &str = "Old,Count\nalpha,1\n";
    const NEW: &str = "New,Units\nbeta,2\ngamma,3\ndelta,4\nepsilon,5\n";
    let (_source, path) = file(format!("{OLD}held,2\nunloaded,3\n").as_bytes());
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("changing.csv", OLD, cx);
            view.path = path.clone();
            view
        },
        |view, cx| {
            view.update(cx, |view, _| view.feed.records = 4);
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            std::fs::write(&path, NEW).expect("replace CSV contents");
            cx.simulate_click(start, gpui::Modifiers::none());
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("New\tUnits\nbeta\t2\ngamma\t3\ndelta\t4\nepsilon\t5\n")
            );
            view.read_with(cx, |view, _| {
                assert!(view.reread_chunks && !view.copy_limited);
                assert_eq!(view.selection.range().unwrap().end.chunk, 4);
            });

            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("Old\tCount\nalpha\t1"));
            view.read_with(cx, |view, _| {
                assert!(!view.reread_chunks && !view.copy_limited);
            });
        },
    );
}

#[test]
fn changed_csv_partial_drag_across_unloaded_row_drops_pending_copy() {
    use gpui::Modifiers;

    const OLD: &str = "Old,Count\nalpha,1\nmissing,2\nlast,3\n";
    let (_source, path) = file(OLD.as_bytes());
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("changing.csv", OLD, cx);
            view.path = path.clone();
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
            view.update(cx, |view, _| {
                let table = &mut view.feed.table;
                table.rows.remove(1);
                table.by_record.remove(&3);
                table.by_record.insert(4, 1);
                table.by_line.remove(&3);
                table.by_line.insert(4, 1);
            });
            std::fs::write(&path, "New,Units\nbeta,9\nchanged,8\nomega,7\n").expect("replace CSV");
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel".into()))
            });
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
            view.read_with(cx, |view, _| {
                assert!(view.selection.contiguous);
                assert!(!view.selection.chunks.contains_key(&2));
                assert!(!view.selection.waiting() && !view.copy_limited);
                assert_eq!(view.selection.text(), None);
                assert_eq!(view.selection.range().unwrap().end.chunk, 3);
            });
        },
    );
}

#[test]
fn triple_click_copies_the_csv_row() {
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("sheet.csv", "Name,Count\nalpha,12\nbeta,34\n", cx);
            view
        },
        |view, cx| {
            let at = view.read_with(cx, |view, _| {
                view.selection
                    .spans
                    .iter()
                    .find(|span| span.chunk == 1)
                    .unwrap()
                    .bounds
                    .center()
            });
            click_count(at, 3, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("alpha\t12"));
        },
    );
}

#[gpui::test]
fn csv_owned_copy_limit_is_withdrawn_on_clear_and_subject_change(app: &mut gpui::TestAppContext) {
    use crate::g2::doc_preview::selection;
    use crate::window::dispatch::test_shell;
    const TEXT: &str = "Name,Other\nalpha,1\n";

    let (source, path) = file(TEXT.as_bytes());
    source
        .set_len(8 * BYTES_PER_MIB + 1)
        .expect("sparse large CSV");
    let (shell, cx) = test_shell::open_root(app, "omarchy");
    let table = cx.update(|window, cx| {
        cx.new(|cx| {
            let mut view = table_view(true);
            view.selection_footer.mount(window, cx);
            view
        })
    });
    let footer = |cx: &mut gpui::VisualTestContext| {
        shell.update(cx, |shell, cx| {
            shell
                .footer(cx)
                .read(cx)
                .message_line()
                .read(cx)
                .drawn()
                .primary
                .to_string()
        })
    };
    for reset in 0..5 {
        table.update(cx, |view, cx| {
            view.set_text("large.csv", TEXT, cx);
            view.path = path.clone();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            table.update(cx, |view, cx| {
                view.feed.records = 4;
                view.select_all_text(window, cx);
            });
        });
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();
        assert_eq!(clipboard(cx).as_deref(), Some("Name\tOther\nalpha\t1\n"));
        assert_eq!(
            footer(cx),
            format!(
                "Copied available rows only. Full copy limit: {} MiB.",
                csv_limit()
            )
        );
        match reset {
            0 => cx.simulate_keystrokes("escape"),
            1 => cx.update(selection::blur),
            2 => table.update(cx, |view, cx| view.set_path("/next.csv", cx)),
            3 => table.update(cx, |view, cx| view.set_text("next.csv", "other\n", cx)),
            _ => {
                table.update(cx, |view, _| view.feed.records = 2);
                cx.simulate_keystrokes("ctrl-a");
            }
        }
        cx.run_until_parked();
        assert!(footer(cx).is_empty());
        table.read_with(cx, |view, _| {
            assert!(!view.copy_limited);
            assert_eq!(view.selection.range().is_some(), reset == 4);
        });
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
