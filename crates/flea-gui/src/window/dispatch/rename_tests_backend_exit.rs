use super::*;

#[gpui::test]
fn ey464_a_backend_that_dies_with_a_rename_out_names_the_rename_in_the_state_slot(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _lines) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    cx.simulate_input("draft");
    cx.simulate_keystrokes("enter");
    receive(
        &shell,
        &mut cx,
        BackendEvent::Failed(crate::backend::Failure {
            key: "window.backend_eof",
            detail: String::new(),
        }),
    );
    draw(&mut cx);
    let (stopped, drawn, error) = shell.update(&mut cx, |shell, cx| {
        let stopped = shell.locale.catalog.tr("jobs.rename.stopped");
        let drawn = shell.surfaces[0]
            .facts(cx)
            .map(|facts| facts.sentence.to_string());
        let errors = shell.status_messages(cx, |messages, _| {
            messages
                .errors()
                .iter()
                .map(|e| e.text.clone())
                .collect::<Vec<_>>()
        });
        (stopped, drawn, errors)
    });
    assert_eq!(
        drawn.as_deref(),
        Some(stopped.as_str()),
        "the state slot names the rename"
    );
    assert_eq!(error, [stopped], "the status bar says that sentence alone");
    assert_eq!(editing(&shell, &mut cx), None, "the editor is closed");
    close(&shell, &mut cx);
}
