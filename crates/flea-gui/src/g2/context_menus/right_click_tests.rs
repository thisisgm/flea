use super::super::join_tests::{open, read, ready};
use gpui::TestAppContext;

#[gpui::test]
fn right_click_paints_before_the_snapshot_or_catalogue_replies(cx: &mut TestAppContext) {
    let mut fixture = open(cx);
    let handle = fixture.handle;
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.begin_menu_kept(
                    0,
                    Some(0),
                    (40., 100.),
                    (false, None, false, true),
                    window,
                    cx,
                );
            })
        })
        .unwrap();
    assert_eq!(read(cx, handle, "contextMenuVisible").stdout, "true\n");
    assert!(read(cx, handle, "contextMenuModel")
        .stdout
        .contains("rename"));
    ready(cx, &mut fixture);
    assert!(read(cx, handle, "contextMenuModel")
        .stdout
        .contains("Text editor"));
}
