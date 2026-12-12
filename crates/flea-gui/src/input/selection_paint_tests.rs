use super::*;

/// Both panes keep membership visible when the cursor moves in and out of the marked set.
#[gpui::test]
fn fixlist_crcmpd1_marks_stay_distinct_from_the_other_pane_cursor(cx: &mut TestAppContext) {
    for (name, theme) in [("catppuccin-latte", LATTE), ("sunset", SUNSET)] {
        let mut app = cx.clone();
        let (shell, cx) = mounted(&mut app, theme, true);
        for cursor in [2, 5] {
            cx.update(|_, cx| {
                shell.update(cx, |shell, _| {
                    shell.focus_side = 0;
                    for side in 0..2 {
                        mark(shell, side, &[2, 3], cursor);
                    }
                })
            });
            draw(cx);
            cx.update(|window, cx| {
                let shell = shell.read(cx);
                for side in 0..2 {
                    let palette = palette(shell, side);
                    let focused = side == 0;
                    let cursor_wash = if focused {
                        palette.accent.opacity(crate::list::CURSOR_WASH)
                    } else {
                        palette.foreground.opacity(GREY_CURSOR)
                    };
                    assert_ne!(palette.marked, cursor_wash);
                    for row in [2, 3] {
                        assert_eq!(
                            plates(shell, side, row, window),
                            [palette.marked],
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
