use super::*;

#[gpui::test]
fn loop4_refresh_jump_replays_arrows_once_on_the_matching_answer(cx: &mut TestAppContext) {
    let (handle, _, _) = open_sample(cx);
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "a", Some("a"), false, false);
    for arrow in ["down", "down", "up"] {
        press(cx, handle, arrow, None, false, false);
    }
    let answer = r#"{"t":"fuzzyjumped","id":1,"query":"a","n":12,"rows":[0,2,5],"best":1,"listing":2,"ms":0.2}"#;
    reply(cx, handle, answer);
    reply(cx, handle, answer);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.jump.owner.typing());
        assert_eq!(host.pane.cursor, 5);
    });
}

#[gpui::test]
fn loop4_refresh_standing_jump_steps_from_the_preserved_cursor(cx: &mut TestAppContext) {
    let (handle, mut read, mut names) = open_sample(cx);
    stand_jump(cx, handle);
    for _ in 0..2 {
        press(cx, handle, "n", Some("n"), false, false);
    }
    edit(cx, handle, |shell, window, cx| {
        shell.transfer_refresh(0, window, cx)
    });
    while read().is_some() {}
    names.remove(1);
    reply(cx, handle, r#"{"t":"listed","path":"/files","n":11}"#);
    reply(cx, handle, &rows_json(3, &names));
    frame(cx, handle);
    let cursor = |cx: &mut TestAppContext| {
        edit(cx, handle, |shell, _, _| {
            shell.panes[0].as_ref().unwrap().pane.cursor
        })
    };
    assert_eq!(cursor(cx), 5);
    let ask = std::iter::from_fn(&mut read)
        .filter(|line| line.contains(r#""c":"fuzzyjump""#))
        .last()
        .expect("the refresh requests matches");
    let id = flea::json::field_usize(&ask, "id").unwrap();
    press(cx, handle, "n", Some("N"), false, true);
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":{id},"query":"n","n":11,"rows":[0,2,5,8],"best":0,"listing":3,"ms":0.1}}"#
        ),
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.jump.matches(3).as_deref(), Some(&[0, 2, 5, 8][..]));
    });
    assert_eq!(cursor(cx), 2);
}
