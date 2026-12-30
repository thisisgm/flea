use super::*;

#[gpui::test]
fn uish_misc_script_jobs_keep_their_backend_side(cx: &mut gpui::TestAppContext) {
    let fixture = open(cx);
    let handle = fixture.handle;
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, _| {
                shell.view = crate::window::startup::View::Dual;
                shell.panes[1] = Some(crate::window::pane::PaneHost::new(
                    "/right".into(),
                    None,
                    620.,
                    &shell.locale,
                ));
                let _ = shell
                    .menu
                    .actions
                    .run("script:left.sh", vec!["/files/a".into()]);
            })
        })
        .unwrap();
    let deliver = |cx: &mut gpui::TestAppContext, side, line: &str| {
        handle
            .update(cx, |root, _, cx| {
                root.shell.update(cx, |shell, cx| {
                    shell.actions_reply(side, line, cx);
                })
            })
            .unwrap();
    };
    deliver(
        cx,
        0,
        r#"{"t":"actionstarted","requestId":1,"id":40,"ok":true,"error":""}"#,
    );
    deliver(
        cx,
        1,
        r#"{"t":"job","job":{"id":40,"state":"failed","output":["right failure"]}}"#,
    );
    assert_eq!(
        read(cx, handle, "lastMessage").stdout.trim(),
        "",
        "right backend's colliding job id must not consume the left script"
    );
    deliver(
        cx,
        0,
        r#"{"t":"job","job":{"id":40,"state":"failed","output":["left failure"]}}"#,
    );
    assert_eq!(
        read(cx, handle, "lastMessage").stdout.trim(),
        "left.sh \u{b7} left failure"
    );
}
