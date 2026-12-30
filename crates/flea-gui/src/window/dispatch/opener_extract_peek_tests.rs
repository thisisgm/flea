//! Archive opens from a neighbouring column use that column's last answer.
use super::*;
use crate::{columns::peeks::Peeked, state::Shell, window::columns_tests::host};
use gpui::{Context, Window};

fn land_peek(
    shell: &mut Shell,
    folder: &str,
    name: &str,
    writable: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let mut doc = host::document(shell, folder, &[(name, false)], false);
    if let Json::Obj(fields) = &mut doc {
        fields.push(("w".into(), Json::Bool(writable)));
    }
    let peek = Peeked::from_json(&doc).unwrap().unwrap();
    let pane = shell.panes[0].as_mut().unwrap();
    let peeks = &mut pane.columns.as_mut().unwrap().area.peeks;
    peeks.pending.track(&peek.path, &peek.sent());
    shell.columns_event(0, &crate::backend::Event::Peeked(doc), window, cx);
}

#[gpui::test]
fn neighbour_archive_uses_the_peek_permission_before_a_listing(cx: &mut TestAppContext) {
    use flea::keys::Context as Keys;
    let (shell, mut cx, _, _keep) = shell(cx);
    switch(&shell, &mut cx, true, true);
    set_cursor(&shell, &mut cx, 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Columns, window, cx);
            land_peek(shell, "/other", "requested.zip", false, window, cx);
            shell.open_file(0, "/other/requested.zip".into(), window, cx);
        });
    });
    assert_eq!(looking(&shell, &mut cx), "true");
    assert!(extracts().is_empty());
    assert!(launched().is_empty());
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.keyboard.context, Keys::Preview);
        assert_ne!(s.quick_look.as_ref().unwrap().meta, 0);
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(looking(&shell, &mut cx), "false");
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.keyboard.context, Keys::Listing);
        assert_eq!(s.quick_look.as_ref().unwrap().meta, 0);
    });
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
    cx.simulate_keystrokes("down");
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "2");
    quit(&shell, &mut cx);
}

#[gpui::test]
fn writable_parent_peek_overrides_an_older_read_only_listing(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _keep) = shell(cx);
    switch(&shell, &mut cx, true, true);
    set_writable(&shell, &cx, "/parent", false);
    let child = "/parent/child";
    let path = "/parent/backup.zip";
    shell.update(&mut cx, |shell, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        assert!(pane.begin(child.into(), Default::default(), pane.now()));
    });
    land(&shell, &mut cx, child, vec![row("note", false)], 2);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Columns, window, cx);
            assert!(shell.archive_parent_read_only(0, path));
            land_peek(shell, "/parent", "backup.zip", true, window, cx);
            assert!(shell.extract_opened(0, path, window, cx));
            let pane = shell.panes[0].as_mut().unwrap();
            let peeks = &mut pane.columns.as_mut().unwrap().area.peeks;
            peeks.retain_paths(&[], child);
            assert!(shell.archive_parent_read_only(0, path));
        });
    });
    assert_eq!(
        extracts(),
        [
            r#"{"c":"archive","op":"extract","path":"/parent/backup.zip","dest":"/parent/backup","menuId":0}"#
        ]
    );
    assert_eq!(looking(&shell, &mut cx), "false");
    quit(&shell, &mut cx);
}
