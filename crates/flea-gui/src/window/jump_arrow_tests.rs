use super::*;

#[gpui::test]
fn vertical_arrows_cycle_matches_without_leaving_the_jump_line(cx: &mut TestAppContext) {
    let (handle, _) = open(cx);
    frame(cx, handle);
    let (listing, total) = edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = vec![1, 4];
        host.input.selection.sync(&host.selected);
        (host.pane.held.listing, host.pane.held.total)
    });
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "a", Some("a"), false, false);
    press(cx, handle, "down", None, false, false);
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":1,"query":"a","n":{total},"rows":[0,2,5],"best":1,"listing":{listing},"ms":0.2}}"#
        ),
    );
    for (arrow, row) in [("down", 5), ("down", 0), ("up", 5), ("up", 2)] {
        press(cx, handle, arrow, None, false, false);
        edit(cx, handle, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.jump.owner.typing());
            assert_eq!(host.pane.cursor, row);
            assert_eq!(host.selected, [1, 4]);
        });
    }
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
