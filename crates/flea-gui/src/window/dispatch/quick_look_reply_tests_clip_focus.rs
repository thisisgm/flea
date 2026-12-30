use super::*;

#[gpui::test]
fn space_in_the_focused_preview_column_on_a_clip_opens_no_card(cx: &mut TestAppContext) {
    use crate::window::{selection_preview::Kind, startup::View};
    let (shell, mut cx, mut requests) = opened(cx);
    let mut listed = rows();
    listed.push(super::super::preview_tests::file("clip.mp4", "video-mp4"));
    land(&shell, &mut cx, "/files", listed, 1);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(View::Columns, window, cx)));
    draw(&mut cx);
    // The column follows the cursor the Columns keys move.
    for _ in 0..4 {
        press(&mut cx, "down");
    }
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "4");
    for _ in 0..4 {
        advance(&mut cx, 400);
    }
    // The folder's class, then the column's own meta and thumb answers, land the clip; a clip decodes nothing to mount.
    let local = crate::list::sizes::Reply::Filesystem {
        path: "/files".into(),
        class: "local".into(),
    };
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, BackendEvent::ListDetails(local), window, cx)
        })
    });
    advance(&mut cx, 400);
    let asked = drain(&mut requests);
    let generation = asked
        .iter()
        .filter(|ask| ask.get("c").and_then(Json::as_str) == Some("meta"))
        .find(|ask| ask.get("media").and_then(Json::as_bool) == Some(true))
        .map(token)
        .expect("the column asks for the clip's meta");
    answer(&shell, &mut cx, meta_reply(generation));
    answer(&shell, &mut cx, thumbed_reply(&asked, 4, ""));
    for _ in 0..4 {
        advance(&mut cx, 400);
    }
    let column = shell
        .read_with(&cx, |shell, _| shell.selection_preview(0))
        .expect("Columns hosts the preview column");
    let decoder = super::super::previewtypes_tests::Decoder::default();
    cx.update(|_, cx| {
        column.update(cx, |column, _| {
            column.set_media_backend(std::rc::Rc::new(decoder.clone()));
        });
    });
    let video = cx.update(|_, cx| matches!(column.read(cx).mounted_kind(), Some((Kind::Video, _))));
    assert!(video, "the column mounted the clip");
    press(&mut cx, "ctrl-tab");
    assert_eq!(
        context(&shell, &mut cx),
        Context::Media,
        "a mounted clip holds the media keys"
    );
    sent(&mut requests, "code");
    press(&mut cx, "space");
    assert_eq!(
        *decoder.started.borrow(),
        1,
        "Space reaches the in-process decoder"
    );
    assert_eq!(
        read(&shell, &mut cx, "previewOpen", &[]),
        "false",
        "a clip opens no card"
    );
    let quick = sent(&mut requests, "code")
        .iter()
        .any(|ask| ask.get("slot").and_then(Json::as_str) == Some("look"));
    assert!(!quick, "no quicklook ask for the clip");
    close(&shell, &mut cx);
}
