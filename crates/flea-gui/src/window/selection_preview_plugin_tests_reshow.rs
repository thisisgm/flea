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

#[gpui::test]
fn plugin_preview_column_paged_preview_only_requests_page_zero(cx: &mut TestAppContext) {
    let mut plugin = previewer(true);
    let Some((_, Json::Obj(fields))) = plugin
        .manifest
        .blocks
        .iter_mut()
        .find(|(key, _)| key == "previewer")
    else {
        panic!("previewer declaration");
    };
    fields.push(("pages".into(), Json::Bool(true)));
    let (mut rig, mut cx) = rig(cx, plugin);
    rig.follow(subject("a.torrent", "application-x-bittorrent"), &mut cx);
    let asks = rig.previews();
    assert_eq!(asks.len(), 1);
    assert_eq!(
        asks[0]
            .get("request")
            .and_then(|request| request.get("page"))
            .and_then(Json::as_f64),
        Some(0.)
    );
    rig.answer(
        &asks[0],
        r#"{"op":"preview","text":"Column page","pages":3}"#,
        &mut cx,
    );
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("pv1-counter").is_none());
    assert!(rig.previews().is_empty());
}
