use super::*;
use std::{cell::Cell, rc::Rc};

#[gpui::test]
fn a_filter_cursor_at_its_end_does_not_notify_the_window(cx: &mut TestAppContext) {
    let (handle, _read) = open(cx);
    frame(cx, handle);
    press(cx, handle, "/", Some("/"), false);
    press(cx, handle, "n", Some("n"), false);
    reply(
        cx,
        handle,
        r#"{"t":"filtered","id":1,"query":"n","n":1000,"rows":[3],"ms":0,"listing":2}"#,
    );
    press(cx, handle, "a", None, true);
    frame(cx, handle);
    assert_eq!(shown(cx, handle), Some(vec![3]));
    press(cx, handle, "up", None, false);
    cx.run_until_parked();
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.filter.owner.up() && !host.filter.owner.typing());
        assert_eq!(host.pane.cursor, 3);
    });
    let changes = Rc::new(Cell::new(0));
    let heard = Rc::clone(&changes);
    let _watch = edit(cx, handle, |_, _, cx| {
        cx.observe_self(move |_, _| heard.set(heard.get() + 1))
    });
    press(cx, handle, "up", None, false);
    press(cx, handle, "up", None, false);
    cx.run_until_parked();
    assert_eq!(changes.get(), 0);
}
