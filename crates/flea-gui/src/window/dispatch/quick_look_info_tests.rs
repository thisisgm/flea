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
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    super::draw(cx);
}

fn tree(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| window.debug_a11y_tree_json().expect("accessibility tree"))
}

#[gpui::test]
fn quick_look_info_follows_the_drawn_file_and_resets_after_close(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    cx.simulate_accessibility_activation();
    let mut notes = file("notes.txt", "text-plain");
    let mut report = file("long-report-filename-".repeat(7).as_str(), "text-plain");
    notes.mtime = 1_700_000_000;
    report.size = 870;
    report.kind = "Plain text document".into();
    report.name.push_str(".txt");
    land(&shell, cx, "/files", vec![notes, report.clone()], 1);
    set_cursor(&shell, cx, 0);
    press(cx, "space");
    land_text(&shell, cx, &mut requests);
    assert!(cx.debug_bounds("pv1-info").is_none());

    press(cx, "i");
    let info = cx
        .debug_bounds("pv1-info")
        .expect("i opens Quick Look info");
    let bar = cx.debug_bounds("pv1-bar").expect("text card header");
    assert!(info.origin.y >= bar.origin.y + bar.size.height);
    assert!(info.origin.x + info.size.width <= bar.origin.x + bar.size.width);
    let a11y = tree(cx);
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
        press(cx, key);
        assert!(
            !tree(cx).contains(&format!("Size: {stale}")),
            "stale metadata after {key}"
        );
        land_text(&shell, cx, &mut requests);
        let a11y = tree(cx);
        assert!(a11y.contains(&format!("{name}. Size: {size}")), "{a11y}");
    }

    press(cx, "i");
    assert!(cx.debug_bounds("pv1-info").is_none());
    press(cx, "i");
    press(cx, "escape");
    assert!(cx.debug_bounds("pv1-info").is_none());
    press(cx, "space");
    land_text(&shell, cx, &mut requests);
    assert!(cx.debug_bounds("pv1-info").is_none());
    close(&shell, cx);
}

#[gpui::test]
fn round2_burst_info_recovers_when_the_listing_changes(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    cx.simulate_accessibility_activation();
    land(
        &shell,
        cx,
        "/files",
        vec![
            file("a.txt", "text-plain"),
            file("b.txt", "text-plain"),
            file("c.txt", "text-plain"),
        ],
        1,
    );
    set_cursor(&shell, cx, 0);
    press(cx, "space");
    land_text(&shell, cx, &mut requests);
    press(cx, "down");
    let code = sent(&mut requests, "code");
    answer(&shell, cx, code_reply(token(&code[0]), &["Second file"], 1));

    press(cx, "down");
    assert_eq!(super::read(&shell, cx, "cursor", &[]), "2");
    assert!(
        sent(&mut requests, "code").is_empty(),
        "burst waits to load c.txt"
    );
    shell.update(cx, |shell, _| {
        let held = &mut shell.panes[0].as_mut().unwrap().pane.held;
        *held = std::rc::Rc::new(crate::list::pane::Held {
            listing: held.listing + 1,
            total: held.total,
            start: held.start,
            rows: held.rows.clone(),
        });
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(66));
    super::draw(cx);
    press(cx, "i");
    assert!(
        cx.debug_bounds("pv1-info").is_some(),
        "the cancelled follow kept info hidden"
    );
    assert!(
        tree(cx).contains("b.txt. Size: "),
        "info stays with the drawn file"
    );
    close(&shell, cx);
}
