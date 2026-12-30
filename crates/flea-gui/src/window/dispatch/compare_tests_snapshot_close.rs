use super::*;

#[gpui::test]
fn a_superseded_or_closed_compare_snapshot_is_closed(cx: &mut gpui::TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    let far = far_listing(&shell, &mut cx, &mut requests);
    let open = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        assert!(
            cx.update(|window, cx| shell.update(cx, |shell, cx| shell.open_compare(0, window, cx)))
        );
        draw(cx);
    };
    let ops = |requests: &mut Lines| -> Vec<(String, u64)> {
        drain(requests)
            .iter()
            .map(|doc| {
                (
                    format!("{} {}", text(doc, "c"), text(doc, "op")),
                    doc.get("id")
                        .or(doc.get("token"))
                        .and_then(Json::as_f64)
                        .unwrap_or(0.) as u64,
                )
            })
            .collect()
    };
    select(&shell, &mut cx, &[0, far]);
    open(&shell, &mut cx);
    let old = token_of(&menu(&mut requests, "snapshot")[0]);
    open(&shell, &mut cx);
    let sent = ops(&mut requests);
    assert_eq!(
        sent[0],
        ("menuaction close".into(), old),
        "the older snapshot closes first"
    );
    assert_eq!(sent[1].0, "menuaction snapshot");
    let pending = sent[1].1;
    // Space on a held file replaces the ask with the card's read.
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.cursor = 0
    });
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    let sent = ops(&mut requests);
    assert_eq!(sent[0], ("menuaction close".into(), pending));
    assert_eq!(sent[1].0, "code ");
    // A Compare asked while that card is open closes its snapshot when the card closes.
    open(&shell, &mut cx);
    let pending = token_of(&menu(&mut requests, "snapshot")[0]);
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "false");
    let expected = [
        ("codeclose ".into(), 0),
        ("menuaction close".into(), pending),
    ];
    assert_eq!(ops(&mut requests), expected);
    close(&shell, &mut cx);
}
