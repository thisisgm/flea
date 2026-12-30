use super::{answer, close, code_reply, drain, file, opened, press, sent, token};
use crate::{
    state::Shell,
    window::dispatch::test_shell::{land, set_cursor},
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn land_text(shell: &Entity<Shell>, cx: &mut VisualTestContext, requests: &mut super::Lines) {
    let code = sent(requests, "code");
    let ask = code.last().expect("Quick Look requested the current text");
    answer(shell, cx, code_reply(token(ask), &["File contents"], 1));
    cx.advance_clock(std::time::Duration::from_millis(300));
    super::draw(cx);
}

fn tree(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| window.debug_a11y_tree_json().expect("accessibility tree"))
}

#[gpui::test]
fn quick_look_info_follows_the_drawn_file_and_resets_after_close(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    cx.simulate_accessibility_activation();
    let mut notes = file("notes.txt", "text-plain");
    let mut report = file("long-report-filename-".repeat(7).as_str(), "text-plain");
    notes.mtime = 1_700_000_000;
    report.size = 870;
    report.kind = "Plain text document".into();
    report.name.push_str(".txt");
    land(&shell, &mut cx, "/files", vec![notes, report.clone()], 1);
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    land_text(&shell, &mut cx, &mut requests);
    assert!(cx.debug_bounds("pv1-info").is_none());

    press(&mut cx, "i");
    let info = cx
        .debug_bounds("pv1-info")
        .expect("i opens Quick Look info");
    let bar = cx.debug_bounds("pv1-bar").expect("text card header");
    assert!(info.origin.y >= bar.origin.y + bar.size.height);
    assert!(info.origin.x + info.size.width <= bar.origin.x + bar.size.width);
    let a11y = tree(&mut cx);
    assert!(
        a11y.contains("Quick Look info")
            && a11y.contains("Size: 64 B")
            && a11y.contains("Modified: "),
        "{a11y}"
    );
    assert!(
        drain(&mut requests).is_empty(),
        "toggling facts must not send IPC"
    );

    for (key, name, size, stale) in [
        ("right", report.name.as_str(), "870 B", "64 B"),
        ("left", "notes.txt", "64 B", "870 B"),
        ("down", report.name.as_str(), "870 B", "64 B"),
        ("up", "notes.txt", "64 B", "870 B"),
    ] {
        press(&mut cx, key);
        assert!(
            !tree(&mut cx).contains(&format!("Size: {stale}")),
            "stale metadata after {key}"
        );
        land_text(&shell, &mut cx, &mut requests);
        let a11y = tree(&mut cx);
        assert!(a11y.contains(&format!("{name}. Size: {size}")), "{a11y}");
    }

    press(&mut cx, "i");
    assert!(cx.debug_bounds("pv1-info").is_none());
    press(&mut cx, "i");
    press(&mut cx, "escape");
    assert!(cx.debug_bounds("pv1-info").is_none());
    press(&mut cx, "space");
    land_text(&shell, &mut cx, &mut requests);
    assert!(cx.debug_bounds("pv1-info").is_none());
    close(&shell, &mut cx);
}

#[gpui::test]
fn round2_burst_info_recovers_when_the_listing_changes(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    cx.simulate_accessibility_activation();
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("a.txt", "text-plain"),
            file("b.txt", "text-plain"),
            file("c.txt", "text-plain"),
        ],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    land_text(&shell, &mut cx, &mut requests);
    press(&mut cx, "down");
    let code = sent(&mut requests, "code");
    answer(
        &shell,
        &mut cx,
        code_reply(token(&code[0]), &["Second file"], 1),
    );

    press(&mut cx, "down");
    assert_eq!(super::read(&shell, &mut cx, "cursor", &[]), "2");
    assert!(
        sent(&mut requests, "code").is_empty(),
        "burst waits to load c.txt"
    );
    shell.update(&mut cx, |shell, _| {
        let held = &mut shell.panes[0].as_mut().unwrap().pane.held;
        *held = std::rc::Rc::new(crate::list::pane::Held {
            listing: held.listing + 1,
            total: held.total,
            start: held.start,
            rows: held.rows.clone(),
        });
    });
    cx.advance_clock(std::time::Duration::from_millis(66));
    super::draw(&mut cx);
    press(&mut cx, "i");
    assert!(
        cx.debug_bounds("pv1-info").is_some(),
        "the cancelled follow kept info hidden"
    );
    assert!(
        tree(&mut cx).contains("b.txt. Size: "),
        "info stays with the drawn file"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn round3_refused_burst_info_recovers_after_a_transfer_refresh(cx: &mut TestAppContext) {
    use std::time::Duration;

    let (shell, mut cx, mut requests) = opened(cx);
    cx.simulate_accessibility_activation();
    let rows = ["a.txt", "b.txt", "c.txt"].map(|name| file(name, "text-plain"));
    land(&shell, &mut cx, "/files", rows.to_vec(), 1);
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    land_text(&shell, &mut cx, &mut requests);
    press(&mut cx, "down");
    let code = sent(&mut requests, "code");
    answer(
        &shell,
        &mut cx,
        code_reply(token(&code[0]), &["Second file"], 1),
    );

    press(&mut cx, "down");
    assert_eq!(super::read(&shell, &mut cx, "cursor", &[]), "2");
    assert!(
        sent(&mut requests, "code").is_empty(),
        "burst waits to load c.txt"
    );
    let refresh_state = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[0].as_ref().expect("the refreshing pane").pane;
            (pane.busy(), pane.cursor, pane.held.listing)
        })
    };
    transfer_refresh(&shell, &mut cx);
    assert_eq!(
        refresh_state(&mut cx),
        (true, 2, 1),
        "the refresh holds the old rows"
    );
    cx.advance_clock(Duration::from_millis(66));
    cx.run_until_parked();
    assert_eq!(
        refresh_state(&mut cx),
        (true, 2, 1),
        "the reply is still held at settle"
    );
    assert!(sent(&mut requests, "code").is_empty(), "c.txt was refused");

    land(&shell, &mut cx, "/files", rows.to_vec(), 2);
    assert!(!refresh_state(&mut cx).0, "the transfer refresh finished");
    press(&mut cx, "i");
    assert!(
        cx.debug_bounds("pv1-info").is_some(),
        "the refused follow kept info hidden after the refresh"
    );
    let a11y = tree(&mut cx);
    assert!(a11y.contains("b.txt. Size: "), "{a11y}");
    close(&shell, &mut cx);
}

fn transfer_refresh(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    use crate::backend::Event;

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Operations(
                    r#"{"t":"transferdone","id":7,"ok":1,"failed":0,"skipped":0,"cancelled":false}"#
                        .into(),
                ),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn round4_refused_direct_open_releases_burst_info(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    cx.simulate_accessibility_activation();
    let rows = ["a.txt", "b.txt", "c.txt", "d.txt"].map(|name| file(name, "text-plain"));
    land(&shell, &mut cx, "/files", rows.to_vec(), 1);

    // A standing filter can still step through the drawn rows during the refresh.
    press(&mut cx, "/ t");
    let filter = sent(&mut requests, "filter");
    let id = filter
        .last()
        .and_then(|ask| ask.get("id"))
        .expect("filter id");
    let id = flea::jsondoc::render_at(id, 0);
    answer(
        &shell,
        &mut cx,
        format!(r#"{{"t":"filtered","id":{id},"query":"t","n":4,"rows":[0,1,2,3],"listing":1}}"#),
    );
    press(&mut cx, "enter");

    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    land_text(&shell, &mut cx, &mut requests);
    press(&mut cx, "down");
    let code = sent(&mut requests, "code");
    answer(
        &shell,
        &mut cx,
        code_reply(token(&code[0]), &["Second file"], 1),
    );
    press(&mut cx, "i");
    assert!(cx.debug_bounds("pv1-info").is_some());
    press(&mut cx, "down down");
    assert_eq!(super::read(&shell, &mut cx, "cursor", &[]), "3");
    assert!(
        cx.debug_bounds("pv1-info").is_none(),
        "the burst defers info"
    );
    assert!(
        sent(&mut requests, "code").is_empty(),
        "the burst defers opens"
    );

    transfer_refresh(&shell, &mut cx);
    press(&mut cx, "up");
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().expect("the refreshing pane").pane;
        assert_eq!((pane.busy(), pane.cursor, pane.held.listing), (true, 2, 1));
        assert_eq!(shell.quick_look.as_ref().expect("open card").row, Some(1));
    });
    assert!(
        sent(&mut requests, "code").is_empty(),
        "the direct open was refused"
    );

    cx.advance_clock(std::time::Duration::from_millis(66));
    land(&shell, &mut cx, "/files", rows.to_vec(), 2);
    assert!(
        cx.debug_bounds("pv1-info").is_some(),
        "the refused direct open kept info hidden after the refresh"
    );
    let a11y = tree(&mut cx);
    assert!(a11y.contains("b.txt. Size: "), "{a11y}");
    close(&shell, &mut cx);
}

#[gpui::test]
fn round3_empty_text_info_has_no_extra_line_clearance(cx: &mut TestAppContext) {
    use gpui::px;

    let (shell, mut cx, mut requests) = opened(cx);
    let mut row = file("empty.txt", "text-plain");
    row.size = 0;
    row.mtime = 1_700_000_000;
    row.kind = "Plain text document".into();
    land(&shell, &mut cx, "/files", vec![row], 1);
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let code = sent(&mut requests, "code");
    answer(&shell, &mut cx, code_reply(token(&code[0]), &[], 0));
    cx.advance_clock(std::time::Duration::from_millis(300));
    super::draw(&mut cx);
    press(&mut cx, "i");
    let info = cx.debug_bounds("pv1-info").expect("empty file info");
    assert_eq!(info.size.height, px(96.), "empty text has no rows to clear");
    close(&shell, &mut cx);
}
