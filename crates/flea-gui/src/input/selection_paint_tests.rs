use super::*;

/// Both panes keep membership visible when the cursor moves in and out of the marked set.
#[gpui::test]
fn fixlist_crcmpd1_marks_stay_distinct_from_the_other_pane_cursor(cx: &mut TestAppContext) {
    for (name, theme) in [("catppuccin-latte", LATTE), ("sunset", SUNSET)] {
        let mut app = cx.clone();
        let (shell, mut cx) = mounted(&mut app, theme, true);
        for cursor in [2, 5] {
            cx.update(|_, cx| {
                shell.update(cx, |shell, _| {
                    shell.focus_side = 0;
                    for side in 0..2 {
                        mark(shell, side, &[2, 3], cursor);
                    }
                })
            });
            draw(&mut cx);
            cx.update(|window, cx| {
                let shell = shell.read(cx);
                for side in 0..2 {
                    let palette = palette(shell, side);
                    let list = shell.panes[side].as_ref().unwrap().list.borrow();
                    let drawn = &list.drawn;
                    let scale = window.scale_factor();
                    let x = f32::from(drawn.bounds.left());
                    let row = drawn.metrics.row;
                    let top = f32::from(drawn.bounds.top()) - drawn.scroll_y;
                    let quads = window.painted_quads();
                    let near = |at: f32, expected: f32| (at / scale - expected).abs() < 0.1;
                    for index in [2, 3, 5] {
                        let y = top + index as f32 * row;
                        assert!(
                            !quads.iter().any(|q| {
                                near(q.bounds.origin.x.0, x + 8.)
                                    && near(q.bounds.origin.y.0, y + ((row - 4.) / 2.).floor())
                                    && near(q.bounds.size.width.0, 4.)
                                    && near(q.bounds.size.height.0, 4.)
                            }),
                            "selection stays on the row surface"
                        );
                        let inset_stroke = quads.iter().any(|q| {
                            near(q.bounds.origin.x.0, x + 3.)
                                && near(q.bounds.origin.y.0, y)
                                && near(q.bounds.size.width.0, drawn.metrics.edge)
                                && near(q.bounds.size.height.0, row)
                        });
                        let stroke = quads.iter().any(|q| {
                            near(q.bounds.origin.x.0, x)
                                && near(q.bounds.origin.y.0, y)
                                && near(q.bounds.size.width.0, drawn.metrics.edge)
                                && near(q.bounds.size.height.0, row)
                        });
                        if side == 1 {
                            assert!(!stroke, "quiet right-pane edge clears the split divider");
                            assert_eq!(inset_stroke, index == cursor);
                        } else {
                            assert!(!inset_stroke, "no extra inset stroke inside active pane");
                            assert_eq!(stroke, index == cursor);
                        }
                    }
                    let focused = side == 0;
                    let cursor_wash = if focused {
                        palette.foreground.opacity(crate::controls::CURSOR)
                    } else {
                        palette.controls.quiet_cursor
                    };
                    let selection = if focused {
                        palette.marked
                    } else {
                        palette.controls.quiet_row
                    };
                    assert_ne!(selection, cursor_wash);
                    for row in [2, 3] {
                        assert_eq!(
                            plates(shell, side, row, window),
                            [selection],
                            "{name} pane {side} row {row} cursor {cursor}"
                        );
                    }
                    let outside = plates(shell, side, 5, window);
                    if cursor == 5 {
                        assert_eq!(outside, [cursor_wash]);
                    } else {
                        assert!(outside.is_empty());
                    }
                }
            });
        }
    }
}
