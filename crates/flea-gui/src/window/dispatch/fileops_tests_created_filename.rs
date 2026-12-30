use super::*;

#[gpui::test]
fn ey421_a_created_filename_ending_in_undo_words_stays_whole(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(&shell, &mut cx, "/files", home(), 1);
    let mut sent = wire(&shell, &mut cx);
    cx.simulate_keystrokes("ctrl-shift-n");
    assert_eq!(
        sent(),
        [r#"{"c":"mkdir","path":"/files","defaultBase":"New Folder","request":1}"#]
    );
    reply(
        &shell,
        &mut cx,
        r#"{"t":"made","request":1,"ok":true,"path":"/files/notes · z undoes"}"#,
    );
    let catalog = catalog(&shell, &mut cx);
    let receipt = lines::made(&catalog, "default", "/files/notes · z undoes");
    assert_eq!(notice(&shell, &mut cx), receipt, "wire receipt stays whole");
    let line = shell.update(&mut cx, |shell, cx| {
        shell.status_messages(cx, |messages, _| messages.line(&catalog, ""))
    });
    assert_eq!(
        line.primary, "Created notes · z undoes",
        "the filename is not advice"
    );
    assert_eq!(
        line.undo, "z undoes",
        "only the generated advice becomes an undo target"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
