use crate::{
    backend::Backend, g2::send_share::join::Pipe, state::tests::shell_with, window::root::Root,
};
use flea::ui_logic_send_share::providers::Facts;
use gpui::{AppContext, KeyDownEvent, Keystroke, TestAppContext};

#[gpui::test]
fn localsend_escape_does_not_cancel_a_running_job(cx: &mut TestAppContext) {
    let (backend, mut requests) = Backend::test_lines();
    let handle = cx.add_window(|_, cx| Root {
        shell: cx.new(|cx| shell_with(backend, cx)),
    });
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                let facts = Facts {
                    localsend_command: "/usr/bin/localsend-cli".into(),
                    ..Facts::default()
                };
                shell.menu.providers.sides[0].menu_opened(
                    &Pipe(None),
                    &facts,
                    None,
                    &[],
                    0,
                );
                shell.open_overlay_copy_to(false, "/files", window, cx);
                shell
                    .overlay
                    .as_ref()
                    .unwrap()
                    .update(cx, |overlay, cx| {
                        overlay.model.dialog = None;
                        assert!(overlay.line(
                            r#"{"t":"job","job":{"id":12,"kind":"copy","head":"Copying a.bin","file":"a.bin","done":1,"total":2,"bytes":1,"totalBytes":2,"itemBytes":1,"rate":1,"left":1,"state":"running","reason":"","output":[],"undo":false,"cancelled":false},"unfinished":1}"#,
                            cx,
                        ));
                    });
                shell.localsend_open(0, &["/files/a.txt".into()], window, cx);
                shell.key(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("escape").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                assert!(!shell.localsend_showing());
                assert!(shell.overlay.is_some());
            });
        })
        .unwrap();
    let lines = std::iter::from_fn(&mut requests).collect::<Vec<_>>();
    assert!(
        !lines
            .iter()
            .any(|line| { line.contains(r#""c":"jobs""#) && line.contains(r#""op":"cancel""#) }),
        "Escape reached the Jobs overlay: {lines:?}"
    );
}
