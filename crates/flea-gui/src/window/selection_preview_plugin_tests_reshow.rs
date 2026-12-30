use super::*;

#[gpui::test]
fn plugin_preview_column_reshows_a_hidden_frame_and_asks_again(cx: &mut TestAppContext) {
    let (mut rig, mut cx) = rig(cx, previewer(true));
    rig.follow(
        subject("ubuntu.torrent", "application-x-bittorrent"),
        &mut cx,
    );
    assert_eq!(rig.previews().len(), 1);
    let preview = rig.preview.clone();
    cx.update(|window, cx| {
        preview.update(cx, |view, cx| view.hide(window, cx));
    });
    cx.run_until_parked();
    rig.follow(
        subject("ubuntu.torrent", "application-x-bittorrent"),
        &mut cx,
    );
    let again = rig.previews();
    assert_eq!(again.len(), 1, "a hidden then reshown frame asks afresh");
    rig.answer(
        &again[0],
        r#"{"op":"preview","text":"Name: ubuntu.iso"}"#,
        &mut cx,
    );
    let mounted = rig.preview.read_with(&cx, |v, _| {
        let frame = v.pending.as_ref().or(v.drawn.as_ref()).unwrap();
        matches!(frame.mounted, Mounted::Doc(_))
    });
    assert!(mounted, "the fresh answer reaches the frame");
}
